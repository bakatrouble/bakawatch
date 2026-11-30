// Local media fixture host for the web e2e suite. Started by Playwright's
// `webServer` (see playwright.config.ts), so it lives as long as the run.
//
// Serves generated WebM clips with Range support under two prefixes:
//   /cors/...     Access-Control-Allow-Origin: *
//   /no-cors/...  no CORS headers
// plus `/text/nope` (not media) and `/cors/unsupported.ts` (an extension the
// resolver rejects before fetching). Extensionless aliases under `/no-cors/`
// (`generic`, `generic-retry`) serve the short clip without a file extension,
// so the resolver takes yt-dlp's generic-extractor path instead of the native
// fast path. `POST /__control/status` flips one path between 200 and 404 for
// the retry test; state is per path, so parallel tests use their own paths.
import { execFileSync } from 'node:child_process';
import { createReadStream, existsSync, mkdirSync, readFileSync, statSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import { handleJellyfin, prepareJellyfinHls } from './jellyfin-fixture.js';

const PORT = Number(process.env.E2E_FIXTURE_PORT ?? 4410);
const HOST = '127.0.0.1';
const MEDIA_DIR = join(tmpdir(), 'bakawatch-e2e-media');
const CLIPS = {
    // Large enough that a seek misses the 256 KiB block cache.
    'big.webm': { bitrate: '2M', file: 'big.webm', seconds: 60, size: '640x360' },
    'long.webm': { file: 'long.webm', seconds: 15, size: '320x180' },
    'short.webm': { file: 'short.webm', seconds: 3, size: '320x180' },
    // MP4 written without faststart: moov at the end of the file.
    'tail.mp4': { bitrate: '2M', file: 'tail.mp4', mp4: true, seconds: 60, size: '640x360' },
    // 21:9 in a 16:9 stage: the letterbox ambient glow test.
    'wide.webm': { file: 'wide.webm', seconds: 15, size: '840x360' },
};
// Extensionless alias -> CLIPS key. The yt-dlp generic-extractor fixtures
// have no media extension; each e2e test keeps its own alias so the per-path
// status overrides never collide in a parallel run.
const CLIP_ALIASES = {
    generic: 'short.webm',
    'generic-retry': 'short.webm',
};

function generateClip(clip) {
    const target = join(MEDIA_DIR, clip.file);
    const ready = existsSync(target) && statSync(target).size > 0;
    if (ready) {
        return;
    }
    execFileSync(
        'ffmpeg',
        [
            '-y',
            '-loglevel',
            'error',
            '-f',
            'lavfi',
            '-i',
            `testsrc=size=${clip.size}:rate=25:duration=${clip.seconds}`,
            '-f',
            'lavfi',
            '-i',
            `sine=frequency=440:duration=${clip.seconds}`,
            '-c:v',
            clip.mp4 ? 'libx264' : 'libvpx-vp9',
            '-b:v',
            clip.bitrate ?? '200k',
            '-c:a',
            clip.mp4 ? 'aac' : 'libopus',
            '-shortest',
            target,
        ],
        { stdio: 'inherit' },
    );
}

function generate() {
    mkdirSync(MEDIA_DIR, { recursive: true });
    prepareJellyfinHls(MEDIA_DIR);
    for (const clip of Object.values(CLIPS)) {
        generateClip(clip);
    }
}

/** path -> forced status (200 or 404). */
const statusOverride = new Map();

function clipNameFor(pathname) {
    const base = pathname.split('/').pop() ?? '';
    if (base in CLIPS) {
        return base;
    }
    return CLIP_ALIASES[base] ?? null;
}

function serveRange({ file, headers, range, res, size }) {
    const [startText, endText] = range.slice('bytes='.length).split('-');
    const start = Number.parseInt(startText ?? '', 10) || 0;
    const end = endText === undefined || endText === '' ? size - 1 : Number.parseInt(endText, 10);
    const last = Math.min(end, size - 1);
    if (start > last) {
        res.writeHead(416, { 'content-range': `bytes */${size}` }).end();
        return;
    }
    res.writeHead(206, {
        ...headers,
        'content-length': String(last - start + 1),
        'content-range': `bytes ${start}-${last}/${size}`,
    });
    createReadStream(file, { end: last, start }).pipe(res);
}

function serveClip({ cors, pathname, req, res }) {
    const name = clipNameFor(pathname);
    const file = join(MEDIA_DIR, CLIPS[name].file);
    const { size } = statSync(file);
    const headers = {
        'accept-ranges': 'bytes',
        'cache-control': 'no-store',
        'content-type': 'video/webm',
        ...(cors ? { 'access-control-allow-origin': '*' } : {}),
    };
    const { range } = req.headers;
    if (typeof range === 'string' && range.startsWith('bytes=')) {
        serveRange({ file, headers, range, res, size });
        return;
    }
    res.writeHead(200, { ...headers, 'content-length': String(size) });
    createReadStream(file).pipe(res);
}

function readBody(req) {
    return new Promise((resolve) => {
        let body = '';
        req.on('data', (chunk) => {
            body += chunk;
        });
        req.on('end', () => {
            try {
                resolve(body === '' ? {} : JSON.parse(body));
            } catch {
                resolve({});
            }
        });
    });
}

function json(res, status, value) {
    res.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(value));
}

generate();

async function setStatusOverride(req, res) {
    const body = await readBody(req);
    const path = typeof body.path === 'string' ? body.path : '';
    const status = body.status === 404 ? 404 : 200;
    if (path === '') {
        json(res, 400, { error: 'path required' });
        return;
    }
    statusOverride.set(path, status);
    json(res, 200, { path, status });
}

function handleResetRoute(req, res, pathname) {
    if (pathname !== '/__control/reset' || req.method !== 'POST') {
        return false;
    }
    statusOverride.clear();
    json(res, 200, { ok: true });
    return true;
}

/** `/health` and the `/__control/*` endpoints; true when the request was handled. */
async function handleControlRoute(req, res, pathname) {
    if (pathname === '/health') {
        res.writeHead(200, { 'content-type': 'text/plain' }).end('ok');
        return true;
    }
    if (pathname === '/__control/status' && req.method === 'POST') {
        await setStatusOverride(req, res);
        return true;
    }
    return handleResetRoute(req, res, pathname);
}

function handleCorsFixture(req, res, pathname) {
    if (pathname === '/text/nope') {
        res.writeHead(200, { 'content-type': 'text/plain' }).end('this is not media at all');
        return true;
    }
    if (pathname.startsWith('/cors/unsupported.ts')) {
        res.writeHead(200, { 'content-type': 'video/mp2t' }).end(
            readFileSync(join(MEDIA_DIR, 'short.webm')),
        );
        return true;
    }
    if (pathname.startsWith('/cors/') && clipNameFor(pathname) !== null) {
        serveClip({ cors: true, pathname, req, res });
        return true;
    }
    return false;
}

function handleNoCorsFixture(req, res, pathname) {
    // Bytes the browser cannot decode: the URL resolves as a direct file, then
    // the player fails on it.
    if (pathname === '/no-cors/broken.webm') {
        res.writeHead(200, { 'content-type': 'video/webm' }).end('not a media stream');
        return true;
    }
    if (pathname.startsWith('/no-cors/') && clipNameFor(pathname) !== null) {
        serveClip({ cors: false, pathname, req, res });
        return true;
    }
    return false;
}

function handleJellyfinRoute(req, res, pathname) {
    if (!pathname.startsWith('/jellyfin/')) {
        return false;
    }
    handleJellyfin(req, res, pathname, MEDIA_DIR, `${HOST}:${PORT}`);
    return true;
}

/** The media, CORS and jellyfin fixtures; true when the request was handled. */
function handleFixtureRoute(req, res, pathname) {
    if (handleCorsFixture(req, res, pathname)) {
        return true;
    }
    if (handleNoCorsFixture(req, res, pathname)) {
        return true;
    }
    return handleJellyfinRoute(req, res, pathname);
}

const server = createServer(async (req, res) => {
    const { pathname } = new URL(req.url ?? '/', `http://${HOST}:${PORT}`);
    if (await handleControlRoute(req, res, pathname)) {
        return;
    }
    if (statusOverride.get(pathname) === 404) {
        res.writeHead(404, { 'content-type': 'text/plain' }).end('not found yet');
        return;
    }
    if (handleFixtureRoute(req, res, pathname)) {
        return;
    }
    res.writeHead(404, { 'content-type': 'text/plain' }).end('no such fixture');
});

server.listen(PORT, HOST, () => {
    process.stdout.write(`fixture media server on http://${HOST}:${PORT}\n`);
});

for (const signal of ['SIGINT', 'SIGTERM']) {
    process.on(signal, () => {
        server.close(() => process.exit(0));
    });
}

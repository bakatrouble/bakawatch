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

const PORT = Number(process.env.E2E_FIXTURE_PORT ?? 4410);
const HOST = '127.0.0.1';
const MEDIA_DIR = join(tmpdir(), 'bakawatch-e2e-media');
const CLIPS = {
    'short.webm': { seconds: 3, file: 'short.webm', size: '320x180' },
    'long.webm': { seconds: 15, file: 'long.webm', size: '320x180' },
    // 21:9 in a 16:9 stage: the letterbox ambient glow test.
    'wide.webm': { seconds: 15, file: 'wide.webm', size: '840x360' },
};
// The Jellyfin movie's HLS segments (SYNC-246): one TS per audio track, the
// same picture with a different tone, so a switch changes what plays.
const JF_SEGMENT_SECONDS = 20;
const JF_AUDIO_TONES = { 1: 440, 2: 880 };

// Extensionless alias -> CLIPS key. The yt-dlp generic-extractor fixtures
// have no media extension; each e2e test keeps its own alias so the per-path
// status overrides never collide in a parallel run.
const CLIP_ALIASES = {
    generic: 'short.webm',
    'generic-retry': 'short.webm',
};

function generate() {
    mkdirSync(MEDIA_DIR, { recursive: true });
    for (const [index, tone] of Object.entries(JF_AUDIO_TONES)) {
        const target = join(MEDIA_DIR, `jf-segment-${index}.ts`);
        if (existsSync(target) && statSync(target).size > 0) {
            continue;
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
                `testsrc=size=320x180:rate=25:duration=${JF_SEGMENT_SECONDS}`,
                '-f',
                'lavfi',
                '-i',
                `sine=frequency=${tone}:duration=${JF_SEGMENT_SECONDS}`,
                '-c:v',
                'libx264',
                '-preset',
                'ultrafast',
                '-pix_fmt',
                'yuv420p',
                '-c:a',
                'aac',
                '-shortest',
                '-f',
                'mpegts',
                target,
            ],
            { stdio: 'inherit' },
        );
    }
    for (const clip of Object.values(CLIPS)) {
        const target = join(MEDIA_DIR, clip.file);
        if (existsSync(target) && statSync(target).size > 0) {
            continue;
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
                'libvpx-vp9',
                '-b:v',
                '200k',
                '-c:a',
                'libopus',
                '-shortest',
                target,
            ],
            { stdio: 'inherit' },
        );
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

function serveClip(req, res, pathname, cors) {
    const name = clipNameFor(pathname);
    const file = join(MEDIA_DIR, CLIPS[name].file);
    const size = statSync(file).size;
    const headers = {
        'content-type': 'video/webm',
        'accept-ranges': 'bytes',
        'cache-control': 'no-store',
        ...(cors ? { 'access-control-allow-origin': '*' } : {}),
    };
    const range = req.headers.range;
    if (typeof range === 'string' && range.startsWith('bytes=')) {
        const [startText, endText] = range.slice('bytes='.length).split('-');
        const start = Number.parseInt(startText ?? '', 10) || 0;
        const end =
            endText === undefined || endText === '' ? size - 1 : Number.parseInt(endText, 10);
        const last = Math.min(end, size - 1);
        if (start > last) {
            res.writeHead(416, { 'content-range': `bytes */${size}` }).end();
            return;
        }
        res.writeHead(206, {
            ...headers,
            'content-range': `bytes ${start}-${last}/${size}`,
            'content-length': String(last - start + 1),
        });
        createReadStream(file, { start, end: last }).pipe(res);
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

// Fake Jellyfin under /jellyfin/ (SYNC-247): one series with two seasons and
// a specials season, a virtual (missing) episode, and a Primary image. Every
// route wants the key in `ApiKey`, the way Jellyfin 12.4 reads it. The key
// matches `JELLYFIN.key` in e2e/support/config.ts (the debug server gets it
// through MEDIA__JELLYFIN_API_KEY in playwright.config.ts).
const JELLYFIN_KEY = 'e2e-jellyfin-key';
const JF_SERIES = '00000000000000000000000000000100';
const JF_SEASONS = {
    '00000000000000000000000000000200': { kind: 'Season', number: 1 },
    '00000000000000000000000000000300': { kind: 'Season', number: 2 },
    '00000000000000000000000000000400': { kind: 'Season', number: 0 },
};
// A movie with two audio languages, a text subtitle and an image subtitle
// (SYNC-246). Its master carries `AudioStreamIndex` as the variant's track.
const JF_MOVIE = '00000000000000000000000000005000';
const JF_SOURCE = '00000000000000000000000000005001';
const JF_MOVIE_STREAMS = [
    { Type: 'Video', Index: 0, Codec: 'h264' },
    {
        Type: 'Audio',
        Index: 1,
        Language: 'eng',
        DisplayTitle: 'English',
        Codec: 'aac',
        IsDefault: true,
    },
    {
        Type: 'Audio',
        Index: 2,
        Language: 'ger',
        DisplayTitle: 'German',
        Codec: 'aac',
        IsDefault: false,
    },
    {
        Type: 'Subtitle',
        Index: 3,
        Language: 'eng',
        DisplayTitle: 'English',
        Codec: 'srt',
        IsDefault: true,
    },
    {
        Type: 'Subtitle',
        Index: 4,
        Language: 'ger',
        DisplayTitle: 'German PGS',
        Codec: 'hdmv_pgs_subtitle',
        IsDefault: false,
    },
];
const JF_EPISODES = [
    jfEpisode('00000000000000000000000000002000', 2, 1, 'Return', 9e9),
    jfEpisode('00000000000000000000000000004000', 0, 1, 'Special', 6e9),
    jfEpisode('00000000000000000000000000001002', 1, 3, 'Missing', null, true),
    jfEpisode('00000000000000000000000000001001', 1, 2, 'Second', 12e9),
    jfEpisode('00000000000000000000000000001000', 1, 1, 'Pilot', 18e9),
];
// A 1x1 PNG for the Primary image route.
const JF_PNG = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==',
    'base64',
);

function jfEpisode(id, season, index, name, ticks, virtual = false) {
    return {
        Id: id,
        Type: 'Episode',
        Name: name,
        SeriesId: JF_SERIES,
        SeriesName: 'Show',
        ParentIndexNumber: season,
        IndexNumber: index,
        RunTimeTicks: ticks ?? undefined,
        LocationType: virtual ? 'Virtual' : 'FileSystem',
        ImageTags: virtual ? {} : { Primary: 'tag' },
    };
}

// An episode's streams when fetched as an item (the listing omits sources,
// like Jellyfin's Episodes call without Fields): one audio track, so an
// imported episode resolves and plays the same way the movie does.
const JF_EPISODE_STREAMS = [
    { Type: 'Video', Index: 0, Codec: 'h264' },
    {
        Type: 'Audio',
        Index: 1,
        Language: 'eng',
        DisplayTitle: 'English',
        Codec: 'aac',
        IsDefault: true,
    },
];

function jfEpisodeItem(episode) {
    if (episode.LocationType === 'Virtual') {
        return episode;
    }
    return {
        ...episode,
        MediaSources: [{ Id: episode.Id, MediaStreams: JF_EPISODE_STREAMS }],
    };
}

// A Jellyfin item's playable files (the movie and every episode), keyed like
// Jellyfin's: `master.m3u8` answers one variant per `AudioStreamIndex`
// (default track 1), each variant is a VOD playlist of one segment, and the
// movie's text subtitle comes as WebVTT. Every URI keeps the key so the relay
// can fetch it.
function serveJellyfinVideo(res, url, rest) {
    const key = `ApiKey=${JELLYFIN_KEY}`;
    const playlist = (body) =>
        res.writeHead(200, { 'content-type': 'application/vnd.apple.mpegurl' }).end(body);
    if (rest === 'master.m3u8') {
        const index = url.searchParams.get('AudioStreamIndex') ?? '1';
        if (!(index in JF_AUDIO_TONES)) {
            json(res, 404, { error: 'no such audio stream' });
            return;
        }
        playlist(
            [
                '#EXTM3U',
                '#EXT-X-VERSION:3',
                '#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=320x180',
                `variant-${index}.m3u8?${key}`,
                '',
            ].join('\n'),
        );
        return;
    }
    const variant = /^variant-([12])\.m3u8$/.exec(rest);
    if (variant !== null) {
        playlist(
            [
                '#EXTM3U',
                '#EXT-X-VERSION:3',
                `#EXT-X-TARGETDURATION:${JF_SEGMENT_SECONDS}`,
                '#EXT-X-PLAYLIST-TYPE:VOD',
                `#EXTINF:${JF_SEGMENT_SECONDS}.0,`,
                `segment-${variant[1]}.ts?${key}`,
                '#EXT-X-ENDLIST',
                '',
            ].join('\n'),
        );
        return;
    }
    const segment = /^segment-([12])\.ts$/.exec(rest);
    if (segment !== null) {
        const file = join(MEDIA_DIR, `jf-segment-${segment[1]}.ts`);
        res.writeHead(200, { 'content-type': 'video/mp2t', 'content-length': statSync(file).size });
        createReadStream(file).pipe(res);
        return;
    }
    if (rest === `${JF_SOURCE}/Subtitles/3/Stream.vtt`) {
        res.writeHead(200, { 'content-type': 'text/vtt' }).end(
            'WEBVTT\n\n00:00:00.000 --> 00:00:05.000\nHello\n',
        );
        return;
    }
    json(res, 404, { error: 'not found' });
}

function serveJellyfin(req, res, pathname) {
    const url = new URL(req.url ?? '/', `http://${HOST}:${PORT}`);
    if (url.searchParams.get('ApiKey') !== JELLYFIN_KEY) {
        json(res, 401, { error: 'unauthorized' });
        return;
    }
    const path = pathname.slice('/jellyfin'.length);
    const image = /^\/Items\/([0-9a-f]{32})\/Images\/Primary$/.exec(path);
    if (image !== null) {
        res.writeHead(200, { 'content-type': 'image/png' }).end(JF_PNG);
        return;
    }
    const episodes = /^\/Shows\/([0-9a-f]{32})\/Episodes$/.exec(path);
    if (episodes !== null) {
        const season = url.searchParams.get('SeasonId');
        const items = JF_EPISODES.filter(
            (item) => season === null || JF_SEASONS[season]?.number === item.ParentIndexNumber,
        );
        json(res, 200, { Items: items, TotalRecordCount: items.length });
        return;
    }
    if (path.startsWith('/Videos/')) {
        const video = /^\/Videos\/[0-9a-f]{32}\//.exec(path);
        if (video !== null) {
            serveJellyfinVideo(res, url, path.slice(video[0].length));
            return;
        }
    }
    // Jellyfin 12.4 refuses the single-item path without a user id, which an
    // API key never has; the server must use the list query below.
    if (/^\/Items\/([0-9a-f]{32})$/.test(path)) {
        json(res, 400, { error: 'Error processing request.' });
        return;
    }
    if (path === '/Items') {
        const id = url.searchParams.get('ids') ?? '';
        const season = JF_SEASONS[id];
        const episode = JF_EPISODES.find((item) => item.Id === id);
        let found = null;
        if (id === JF_SERIES) {
            found = { Id: id, Type: 'Series', Name: 'Show' };
        } else if (id === JF_MOVIE) {
            found = {
                Id: id,
                Type: 'Movie',
                Name: 'Bilingual',
                RunTimeTicks: JF_SEGMENT_SECONDS * 10_000_000,
                ImageTags: {},
                MediaSources: [{ Id: JF_SOURCE, MediaStreams: JF_MOVIE_STREAMS }],
            };
        } else if (episode !== undefined) {
            found = jfEpisodeItem(episode);
        } else if (season !== undefined) {
            found = {
                Id: id,
                Type: 'Season',
                Name: `Season ${season.number}`,
                SeriesId: JF_SERIES,
            };
        }
        const items = found === null ? [] : [found];
        json(res, 200, { Items: items, TotalRecordCount: items.length });
        return;
    }
    json(res, 404, { error: 'not found' });
}

generate();

const server = createServer(async (req, res) => {
    const pathname = new URL(req.url ?? '/', `http://${HOST}:${PORT}`).pathname;
    if (pathname === '/health') {
        res.writeHead(200, { 'content-type': 'text/plain' }).end('ok');
        return;
    }
    if (pathname === '/__control/status' && req.method === 'POST') {
        const body = await readBody(req);
        const path = typeof body.path === 'string' ? body.path : '';
        const status = body.status === 404 ? 404 : 200;
        if (path === '') {
            json(res, 400, { error: 'path required' });
            return;
        }
        statusOverride.set(path, status);
        json(res, 200, { path, status });
        return;
    }
    if (pathname === '/__control/reset' && req.method === 'POST') {
        statusOverride.clear();
        json(res, 200, { ok: true });
        return;
    }
    if (statusOverride.get(pathname) === 404) {
        res.writeHead(404, { 'content-type': 'text/plain' }).end('not found yet');
        return;
    }
    if (pathname === '/text/nope') {
        res.writeHead(200, { 'content-type': 'text/plain' }).end('this is not media at all');
        return;
    }
    if (pathname.startsWith('/cors/unsupported.ts')) {
        res.writeHead(200, { 'content-type': 'video/mp2t' }).end(
            readFileSync(join(MEDIA_DIR, 'short.webm')),
        );
        return;
    }
    if (pathname.startsWith('/cors/') && clipNameFor(pathname) !== null) {
        serveClip(req, res, pathname, true);
        return;
    }
    if (pathname.startsWith('/no-cors/') && clipNameFor(pathname) !== null) {
        serveClip(req, res, pathname, false);
        return;
    }
    if (pathname.startsWith('/jellyfin/')) {
        serveJellyfin(req, res, pathname);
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

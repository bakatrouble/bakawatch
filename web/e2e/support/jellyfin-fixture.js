// Fake Jellyfin host for the web e2e suite, mounted by fixture-server.js
// under /jellyfin/ (SYNC-247, extended for the caption specs): one series
// with two seasons and a specials season, a virtual (missing) episode, and a
// Primary image. Every route wants the key in `ApiKey`, the way Jellyfin 12.4
// reads it. The key matches `JELLYFIN.key` in e2e/support/config.ts (the
// debug server gets it through MEDIA__JELLYFIN_API_KEY in
// playwright.config.ts).
//
// Two episodes resolve to a playable relay plan: a generated HLS stream (one
// variant, MPEG-TS segments) and WebVTT subtitle tracks, a default English
// one and a Spanish one.
import { execFileSync } from 'node:child_process';
import { createReadStream, existsSync, mkdirSync, renameSync, rmSync, statSync } from 'node:fs';
import { join } from 'node:path';

export const JELLYFIN_KEY = 'e2e-jellyfin-key';

const JF_SERIES = '00000000000000000000000000000100';
const JF_SEASONS = {
    '00000000000000000000000000000200': { kind: 'Season', number: 1 },
    '00000000000000000000000000000300': { kind: 'Season', number: 2 },
    '00000000000000000000000000000400': { kind: 'Season', number: 0 },
};

// Subtitle streams of the two playable episodes: a default English track and
// a Spanish one, both served as WebVTT.
const JF_SUBTITLES = [
    {
        Type: 'Subtitle',
        Index: 1,
        Language: 'eng',
        Title: 'English',
        Codec: 'vtt',
        IsDefault: true,
    },
    {
        Type: 'Subtitle',
        Index: 2,
        Language: 'spa',
        Title: 'Spanish',
        Codec: 'vtt',
        IsDefault: false,
    },
];

const JF_EPISODES = [
    jfEpisode('00000000000000000000000000002000', 2, 1, 'Return', 9e9),
    jfEpisode('00000000000000000000000000004000', 0, 1, 'Special', 6e9),
    jfEpisode('00000000000000000000000000001002', 1, 3, 'Missing', null, true),
    jfEpisode('00000000000000000000000000001001', 1, 2, 'Second', 12e9, false, JF_SUBTITLES),
    jfEpisode('00000000000000000000000000001000', 1, 1, 'Pilot', 18e9, false, JF_SUBTITLES),
];
const JF_EPISODE_BY_ID = new Map(JF_EPISODES.map((episode) => [episode.Id, episode]));

// A 1x1 PNG for the Primary image route.
const JF_PNG = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==',
    'base64',
);

function jfEpisode(id, season, index, name, ticks, virtual = false, subtitles = []) {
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
        // A media source only for the episodes that carry subtitle streams;
        // the resolver reads its Id for the track and master URLs.
        MediaSources: subtitles.length > 0 ? [{ Id: `${id}-source`, MediaStreams: subtitles }] : [],
    };
}

// --- HLS + WebVTT fixtures for the caption specs ---

const HLS_SECONDS = 15;

/** Generate the HLS stream once per machine (parallel suites share the dir). */
export function prepareJellyfinHls(mediaDir) {
    const target = join(mediaDir, 'hls-captions');
    if (existsSync(join(target, 'variant.m3u8'))) {
        return;
    }
    const staging = join(mediaDir, `hls-captions-${process.pid}`);
    rmSync(staging, { recursive: true, force: true });
    mkdirSync(staging, { recursive: true });
    execFileSync(
        'ffmpeg',
        [
            '-y',
            '-loglevel',
            'error',
            '-f',
            'lavfi',
            '-i',
            `testsrc=size=320x180:rate=25:duration=${HLS_SECONDS}`,
            '-f',
            'lavfi',
            '-i',
            `sine=frequency=440:duration=${HLS_SECONDS}`,
            '-c:v',
            'libx264',
            '-preset',
            'veryfast',
            '-profile:v',
            'baseline',
            '-pix_fmt',
            'yuv420p',
            '-g',
            '50',
            '-c:a',
            'aac',
            '-b:a',
            '64k',
            '-f',
            'hls',
            '-hls_time',
            '3',
            '-hls_playlist_type',
            'vod',
            '-hls_segment_filename',
            join(staging, 'seg%d.ts'),
            join(staging, 'variant.m3u8'),
        ],
        { stdio: 'inherit' },
    );
    try {
        renameSync(staging, target);
    } catch {
        // Another suite finished first; its directory is the same stream.
        rmSync(staging, { recursive: true, force: true });
    }
}

function hlsDir(mediaDir) {
    return join(mediaDir, 'hls-captions');
}

function playlistUrl(host, itemId, file) {
    return `http://${host}/jellyfin/Videos/${itemId}/${file}?ApiKey=${JELLYFIN_KEY}`;
}

// The transcoded master a Jellyfin item resolves to: one variant, absolute
// URIs carrying the key like a real Jellyfin server's playlists.
function jfMaster(host, itemId) {
    return [
        '#EXTM3U',
        '#EXT-X-STREAM-INF:BANDWIDTH=600000,RESOLUTION=320x180,CODECS="avc1.42c01e,mp4a.40.2"',
        playlistUrl(host, itemId, 'variant.m3u8'),
        '',
    ].join('\n');
}

function jfVariant(mediaDir, host, itemId) {
    const lines = [
        '#EXTM3U',
        '#EXT-X-VERSION:3',
        '#EXT-X-TARGETDURATION:3',
        '#EXT-X-PLAYLIST-TYPE:VOD',
    ];
    let index = 0;
    while (existsSync(join(hlsDir(mediaDir), `seg${index}.ts`))) {
        lines.push('#EXTINF:3.0,', playlistUrl(host, itemId, `seg${index}.ts`));
        index += 1;
    }
    lines.push('#EXT-X-ENDLIST', '');
    return lines.join('\n');
}

function jfWebVtt(index) {
    const text = index === 1 ? 'English captions' : 'Spanish captions';
    return ['WEBVTT', '', '00:00:00.000 --> 00:00:15.000', text, ''].join('\n');
}

function serveVideo(res, mediaDir, host, path) {
    const master = /^\/Videos\/[0-9a-f]{32}\/master\.m3u8$/.exec(path);
    if (master !== null) {
        res.writeHead(200, { 'content-type': 'application/vnd.apple.mpegurl' }).end(
            jfMaster(host, path.split('/')[2]),
        );
        return;
    }
    const variant = /^\/Videos\/[0-9a-f]{32}\/variant\.m3u8$/.exec(path);
    if (variant !== null) {
        res.writeHead(200, { 'content-type': 'application/vnd.apple.mpegurl' }).end(
            jfVariant(mediaDir, host, path.split('/')[2]),
        );
        return;
    }
    const segment = /^\/Videos\/[0-9a-f]{32}\/seg(\d+)\.ts$/.exec(path);
    if (segment !== null) {
        const file = join(hlsDir(mediaDir), `seg${segment[1]}.ts`);
        if (!existsSync(file)) {
            res.writeHead(404, { 'content-type': 'text/plain' }).end('no such segment');
            return;
        }
        res.writeHead(200, {
            'content-type': 'video/mp2t',
            'content-length': String(statSync(file).size),
        });
        createReadStream(file).pipe(res);
        return;
    }
    const subtitle = /^\/Videos\/[0-9a-f]{32}\/[^/]+\/Subtitles\/(\d+)\/Stream\.vtt$/.exec(path);
    if (subtitle !== null) {
        res.writeHead(200, { 'content-type': 'text/vtt', 'access-control-allow-origin': '*' }).end(
            jfWebVtt(Number(subtitle[1])),
        );
        return;
    }
    res.writeHead(404, { 'content-type': 'text/plain' }).end('no such video route');
}

function json(res, status, value) {
    res.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(value));
}

/**
 * Answer one `/jellyfin/...` request. `mediaDir` is where the HLS stream
 * lives; `host` is the fixture's own `host:port` for absolute playlist URIs.
 */
export function handleJellyfin(req, res, pathname, mediaDir, host) {
    const url = new URL(req.url ?? '/', `http://${host}`);
    if (url.searchParams.get('ApiKey') !== JELLYFIN_KEY) {
        json(res, 401, { error: 'unauthorized' });
        return;
    }
    const path = pathname.slice('/jellyfin'.length);
    if (path.startsWith('/Videos/')) {
        serveVideo(res, mediaDir, host, path);
        return;
    }
    if (/^\/Items\/([0-9a-f]{32})\/Images\/Primary$/.test(path)) {
        res.writeHead(200, { 'content-type': 'image/png' }).end(JF_PNG);
        return;
    }
    if (/^\/Shows\/([0-9a-f]{32})\/Episodes$/.test(path)) {
        const season = url.searchParams.get('SeasonId');
        const items = JF_EPISODES.filter(
            (item) => season === null || JF_SEASONS[season]?.number === item.ParentIndexNumber,
        );
        json(res, 200, { Items: items, TotalRecordCount: items.length });
        return;
    }
    // Jellyfin 12.4 refuses the single-item path without a user id, which an
    // API key never has; the server must use the list query below.
    if (/^\/Items\/[0-9a-f]{32}$/.test(path)) {
        json(res, 400, { error: 'Error processing request.' });
        return;
    }
    if (path === '/Items') {
        const id = url.searchParams.get('ids') ?? '';
        const season = JF_SEASONS[id];
        let found = JF_EPISODE_BY_ID.get(id) ?? null;
        if (id === JF_SERIES) {
            found = { Id: id, Type: 'Series', Name: 'Show' };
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

// Fake Jellyfin host for the web e2e suite, mounted by fixture-server.js
// under /jellyfin/. One series with two seasons and a specials season, a
// virtual (missing) episode, a Primary image, and a movie with two audio
// languages, a text subtitle and an image subtitle. Every route wants the key
// in `ApiKey`, the way Jellyfin 12.4 reads it; the key matches `JELLYFIN.key`
// in e2e/support/config.ts (the debug server gets it through
// MEDIA__JELLYFIN_API_KEY in playwright.config.ts).
//
// Playable files are Jellyfin's own: `master.m3u8` answers one variant per
// `AudioStreamIndex`, each variant is a VOD playlist of one generated
// MPEG-TS segment, and a text subtitle comes as WebVTT under
// `Videos/{item}/{source}/Subtitles/{index}/Stream.vtt`. The two playable
// episodes also carry a default English subtitle and a Spanish one, for the
// caption specs. Every URL keeps the key so the relay can fetch it.
import { execFileSync } from 'node:child_process';
import { createReadStream, existsSync, mkdirSync, statSync } from 'node:fs';
import { join } from 'node:path';

export const JELLYFIN_KEY = 'e2e-jellyfin-key';

const JF_SEGMENT_SECONDS = 20;
const JF_AUDIO_TONES = { 1: 440, 2: 880 };

const JF_SERIES = '00000000000000000000000000000100';
const JF_SEASONS = {
    '00000000000000000000000000000200': { kind: 'Season', number: 1 },
    '00000000000000000000000000000300': { kind: 'Season', number: 2 },
    '00000000000000000000000000000400': { kind: 'Season', number: 0 },
};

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

// Subtitles of the two playable episodes (SYNC-268): a default English track
// and a Spanish one, both served as WebVTT.
const JF_EPISODE_SUBTITLES = [
    {
        Type: 'Subtitle',
        Index: 2,
        Language: 'eng',
        Title: 'English',
        Codec: 'vtt',
        IsDefault: true,
    },
    {
        Type: 'Subtitle',
        Index: 3,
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
    jfEpisode(
        '00000000000000000000000000001001',
        1,
        2,
        'Second',
        12e9,
        false,
        JF_EPISODE_SUBTITLES,
    ),
    jfEpisode('00000000000000000000000000001000', 1, 1, 'Pilot', 18e9, false, JF_EPISODE_SUBTITLES),
];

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
        subtitles,
    };
}

// The episode's streams when fetched as an item (the listing omits sources,
// like Jellyfin's Episodes call without Fields): one audio track, plus the
// episode's own subtitles.
function jfEpisodeStreams(episode) {
    return [
        { Type: 'Video', Index: 0, Codec: 'h264' },
        {
            Type: 'Audio',
            Index: 1,
            Language: 'eng',
            DisplayTitle: 'English',
            Codec: 'aac',
            IsDefault: true,
        },
        ...episode.subtitles,
    ];
}

function jfEpisodeItem(episode) {
    if (episode.LocationType === 'Virtual') {
        const { subtitles, ...item } = episode;
        return item;
    }
    const { subtitles, ...item } = episode;
    return {
        ...item,
        MediaSources: [{ Id: episode.Id, MediaStreams: jfEpisodeStreams({ subtitles }) }],
    };
}

function json(res, status, value) {
    res.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(value));
}

/** Generate the movie's HLS segment per audio track, once per run. */
export function prepareJellyfinHls(mediaDir) {
    mkdirSync(mediaDir, { recursive: true });
    for (const [index, tone] of Object.entries(JF_AUDIO_TONES)) {
        const target = join(mediaDir, `jf-segment-${index}.ts`);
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
}

/** WebVTT body of one subtitle stream: English for the default index, Spanish otherwise. */
function jfWebVtt(index) {
    const text = index === 2 ? 'Hello' : 'Hola';
    return `WEBVTT\n\n00:00:00.000 --> 00:00:05.000\n${text}\n`;
}

/** A playable item's files: master, variants, segments and text subtitles. */
function serveVideo(res, url, rest, mediaDir) {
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
        const file = join(mediaDir, `jf-segment-${segment[1]}.ts`);
        res.writeHead(200, { 'content-type': 'video/mp2t', 'content-length': statSync(file).size });
        createReadStream(file).pipe(res);
        return;
    }
    const subtitle = /^[0-9a-f]{32}\/Subtitles\/([0-9]+)\/Stream\.vtt$/.exec(rest);
    if (subtitle !== null) {
        res.writeHead(200, { 'content-type': 'text/vtt' }).end(jfWebVtt(Number(subtitle[1])));
        return;
    }
    json(res, 404, { error: 'not found' });
}

/** Route one `/jellyfin/…` request. `host` is the fixture's own `host:port`. */
export function handleJellyfin(req, res, pathname, mediaDir, host) {
    const url = new URL(req.url ?? '/', `http://${host}`);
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
        ).map(({ subtitles, ...item }) => item);
        json(res, 200, { Items: items, TotalRecordCount: items.length });
        return;
    }
    if (path.startsWith('/Videos/')) {
        const video = /^\/Videos\/[0-9a-f]{32}\//.exec(path);
        if (video !== null) {
            serveVideo(res, url, path.slice(video[0].length), mediaDir);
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

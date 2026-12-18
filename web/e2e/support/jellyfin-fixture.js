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
// The styled show ships a font attachment the ASS styles name (Arial). Any TTF works;
// E2E_FONT_FILE overrides the default system file.
const JF_FONT_PATH =
    process.env.E2E_FONT_FILE ?? '/usr/share/fonts/liberation/LiberationSans-Regular.ttf';
const JF_STYLED_ID = '00000000000000000000000000001008';
const JF_STYLED_ATTACHMENTS = existsSync(JF_FONT_PATH)
    ? [
          { FileName: 'Arial.ttf', Index: 0, MimeType: 'application/x-truetype-font' },
          { FileName: 'Trebuchet MS.ttf', Index: 1, MimeType: 'application/x-truetype-font' },
      ]
    : [];
import { join } from 'node:path';

export const JELLYFIN_KEY = 'e2e-jellyfin-key';

const JF_KEY_QUERY = `ApiKey=${JELLYFIN_KEY}`;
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
    // The frame height gives the server a quality ladder (720p, 480p, 360p below it).
    { Codec: 'h264', Height: 1080, Index: 0, Type: 'Video' },
    {
        Codec: 'aac',
        DisplayTitle: 'English',
        Index: 1,
        IsDefault: true,
        Language: 'eng',
        Type: 'Audio',
    },
    {
        Codec: 'aac',
        DisplayTitle: 'German',
        Index: 2,
        IsDefault: false,
        Language: 'ger',
        Type: 'Audio',
    },
    {
        Codec: 'srt',
        DisplayTitle: 'English',
        Index: 3,
        IsDefault: true,
        Language: 'eng',
        Type: 'Subtitle',
    },
    {
        Codec: 'hdmv_pgs_subtitle',
        DisplayTitle: 'German PGS',
        Index: 4,
        IsDefault: false,
        Language: 'ger',
        Type: 'Subtitle',
    },
];

// Subtitles of the two playable episodes: a default English track
// and a Spanish one, both served as WebVTT.
const JF_EPISODE_SUBTITLES = [
    {
        Codec: 'vtt',
        Index: 2,
        IsDefault: true,
        Language: 'eng',
        Title: 'English',
        Type: 'Subtitle',
    },
    {
        Codec: 'vtt',
        Index: 3,
        IsDefault: false,
        Language: 'spa',
        Title: 'Spanish',
        Type: 'Subtitle',
    },
];

// Track-set cases for the item-transition specs: Swapped lists Spanish (default) before English,
// Lean has English only, Mixed has Spanish and French.
function jfSubtitle(index, language, title, isDefault) {
    return {
        Codec: 'vtt',
        Index: index,
        IsDefault: isDefault,
        Language: language,
        Title: title,
        Type: 'Subtitle',
    };
}

const JF_SWAPPED_SUBTITLES = [
    jfSubtitle(6, 'spa', 'Spanish', true),
    jfSubtitle(5, 'eng', 'English', false),
];
const JF_LEAN_SUBTITLES = [jfSubtitle(5, 'eng', 'English', true)];
const JF_MIXED_SUBTITLES = [
    jfSubtitle(6, 'spa', 'Spanish', true),
    jfSubtitle(7, 'fre', 'French', false),
];
// The styled show's track list, copied from the real item (Jellyfin MediaStreams, read
// 2026-12-18): an external SRT, then ASS tracks. The default flag sits on the untagged
// 'Надписи' track, not on English. Language codes are Jellyfin's three-letter ones.
const JF_STYLED_TRACKS = [
    { codec: 'subrip', external: true, index: 0, language: 'jpn', title: 'jimaku' },
    { codec: 'ass', index: 4, isDefault: true, title: 'Надписи' },
    // The Russian track names its own font family, so its font set differs from the others.
    { codec: 'ass', font: 'Trebuchet MS', index: 5, language: 'rus', title: 'Полные' },
    { codec: 'ass', index: 6, language: 'eng', title: 'English' },
    { codec: 'ass', index: 7, language: 'por', title: 'Portuguese(Brazil)' },
    { codec: 'ass', index: 8, language: 'spa', title: 'Spanish(Latin_America)' },
    { codec: 'ass', index: 9, language: 'spa', title: 'Spanish' },
    { codec: 'ass', index: 10, language: 'fra', title: 'French' },
    { codec: 'ass', index: 11, language: 'deu', title: 'German' },
    { codec: 'ass', index: 12, language: 'ita', title: 'Italian' },
    { codec: 'ass', index: 13, language: 'rus', title: 'Russian' },
];
const JF_STYLED_SUBTITLES = JF_STYLED_TRACKS.map((track) => ({
    Codec: track.codec,
    Index: track.index,
    IsDefault: track.isDefault === true,
    IsExternal: track.external === true,
    Language: track.language,
    Title: track.title,
    Type: 'Subtitle',
}));

// Fetched by id only (the subtitle specs add them by URL); the season and series listings leave
// them out, so the import specs keep their episode counts.
const JF_TRACK_CASES = new Set([
    '00000000000000000000000000001005',
    '00000000000000000000000000001006',
    '00000000000000000000000000001007',
    '00000000000000000000000000001008',
]);

const JF_EPISODES = [
    jfEpisode({
        id: '00000000000000000000000000002000',
        index: 1,
        name: 'Return',
        season: 2,
        ticks: 9e9,
    }),
    jfEpisode({
        id: '00000000000000000000000000004000',
        index: 1,
        name: 'Special',
        season: 0,
        ticks: 6e9,
    }),
    jfEpisode({
        id: '00000000000000000000000000001002',
        index: 3,
        name: 'Missing',
        season: 1,
        ticks: null,
        virtual: true,
    }),
    jfEpisode({
        id: '00000000000000000000000000001001',
        index: 2,
        name: 'Second',
        season: 1,
        subtitles: JF_EPISODE_SUBTITLES,
        ticks: 12e9,
    }),
    jfEpisode({
        id: '00000000000000000000000000001000',
        index: 1,
        name: 'Pilot',
        season: 1,
        subtitles: JF_EPISODE_SUBTITLES,
        ticks: 18e9,
    }),
    jfEpisode({
        id: '00000000000000000000000000001005',
        index: 4,
        name: 'Swapped',
        season: 1,
        subtitles: JF_SWAPPED_SUBTITLES,
        ticks: 12e9,
    }),
    jfEpisode({
        id: '00000000000000000000000000001006',
        index: 5,
        name: 'Lean',
        season: 1,
        subtitles: JF_LEAN_SUBTITLES,
        ticks: 12e9,
    }),
    jfEpisode({
        id: '00000000000000000000000000001007',
        index: 6,
        name: 'Mixed',
        season: 1,
        subtitles: JF_MIXED_SUBTITLES,
        ticks: 12e9,
    }),
    jfEpisode({
        id: '00000000000000000000000000001008',
        index: 7,
        name: 'Styled',
        season: 1,
        subtitles: JF_STYLED_SUBTITLES,
        ticks: 12e9,
    }),
];

// A 1x1 PNG for the Primary image route.
const JF_PNG = Buffer.from(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==',
    'base64',
);

function jfEpisode({ id, index, name, season, subtitles = [], ticks, virtual = false }) {
    return {
        Id: id,
        ImageTags: virtual ? {} : { Primary: 'tag' },
        IndexNumber: index,
        LocationType: virtual ? 'Virtual' : 'FileSystem',
        Name: name,
        ParentIndexNumber: season,
        RunTimeTicks: ticks ?? undefined,
        SeriesId: JF_SERIES,
        SeriesName: 'Show',
        Type: 'Episode',
        subtitles,
    };
}

// A shallow copy of an episode without its listing-only `subtitles` member.
function withoutSubtitles(episode) {
    const copy = { ...episode };
    delete copy.subtitles;
    return copy;
}

// The episode's streams when fetched as an item (the listing omits sources,
// like Jellyfin's Episodes call without Fields): one audio track, plus the
// episode's own subtitles.
function jfEpisodeStreams(episode) {
    return [
        { Codec: 'h264', Index: 0, Type: 'Video' },
        {
            Codec: 'aac',
            DisplayTitle: 'English',
            Index: 1,
            IsDefault: true,
            Language: 'eng',
            Type: 'Audio',
        },
        ...episode.subtitles,
    ];
}

function jfEpisodeItem(episode) {
    const item = withoutSubtitles(episode);
    if (episode.LocationType === 'Virtual') {
        return item;
    }
    return {
        ...item,
        MediaSources: [
            {
                Id: episode.Id,
                MediaAttachments: episode.Id === JF_STYLED_ID ? JF_STYLED_ATTACHMENTS : [],
                MediaStreams: jfEpisodeStreams(episode),
            },
        ],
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
        if (!existsSync(target) || statSync(target).size === 0) {
            writeJellyfinSegment(target, tone);
        }
    }
}

function writeJellyfinSegment(target, tone) {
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

// Cues per subtitle stream index. Index 5 has a boundary at 2 s ("Alpha" then "Beta") for the
// cue-timing spec; the others are one cue over 0-5 s.
const JF_CUES = {
    2: [[0, 5, 'Hello']],
    3: [[0, 5, 'Hola']],
    5: [
        [0, 2, 'Alpha'],
        [2, 5, 'Beta'],
    ],
    6: [[0, 5, 'Uno']],
    7: [[0, 5, 'Bonjour']],
};

/** WebVTT body of one subtitle stream; an index without a cue table gets one "Hola" cue. */
function jfWebVtt(index) {
    const cues = JF_CUES[index] ?? [[0, 5, 'Hola']];
    const body = cues.map(
        ([start, end, text]) => `${jfStamp(start)} --> ${jfStamp(end)}\n${text}\n`,
    );
    return `WEBVTT\n\n${body.join('\n')}`;
}

function jfStamp(seconds) {
    return `00:00:${String(seconds).padStart(2, '0')}.000`;
}

function writePlaylist(res, body) {
    res.writeHead(200, { 'content-type': 'application/vnd.apple.mpegurl' }).end(body);
}

function serveMaster(res, url, rest) {
    if (rest !== 'master.m3u8') {
        return false;
    }
    const index = url.searchParams.get('AudioStreamIndex') ?? '1';
    if (!(index in JF_AUDIO_TONES)) {
        json(res, 404, { error: 'no such audio stream' });
        return true;
    }
    writePlaylist(
        res,
        [
            '#EXTM3U',
            '#EXT-X-VERSION:3',
            '#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=320x180',
            `variant-${index}.m3u8?${JF_KEY_QUERY}`,
            '',
        ].join('\n'),
    );
    return true;
}

function serveVariant(res, rest) {
    const variant = /^variant-(?<index>[12])\.m3u8$/.exec(rest);
    if (variant === null) {
        return false;
    }
    writePlaylist(
        res,
        [
            '#EXTM3U',
            '#EXT-X-VERSION:3',
            `#EXT-X-TARGETDURATION:${JF_SEGMENT_SECONDS}`,
            '#EXT-X-PLAYLIST-TYPE:VOD',
            `#EXTINF:${JF_SEGMENT_SECONDS}.0,`,
            `segment-${variant[1]}.ts?${JF_KEY_QUERY}`,
            '#EXT-X-ENDLIST',
            '',
        ].join('\n'),
    );
    return true;
}

function serveSegment(mediaDir, res, rest) {
    const segment = /^segment-(?<index>[12])\.ts$/.exec(rest);
    if (segment === null) {
        return false;
    }
    const file = join(mediaDir, `jf-segment-${segment[1]}.ts`);
    res.writeHead(200, { 'content-length': statSync(file).size, 'content-type': 'video/mp2t' });
    createReadStream(file).pipe(res);
    return true;
}

// The styled show's own files: each ASS track says its title on screen, so a test can tell
// the tracks apart by what is drawn. The SRT track is plain text for the same reason.
function jfStyledAss(track) {
    return [
        '[Script Info]',
        'ScriptType: v4.00+',
        'PlayResX: 1280',
        'PlayResY: 720',
        '',
        '[V4+ Styles]',
        'Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding',
        `Style: Default,${track.font ?? 'Arial'},48,&H00FFFFFF,&H000000FF,&H00000000,&H64000000,0,0,0,0,100,100,0,0,1,2,0,2,10,10,20,1`,
        '',
        '[Events]',
        'Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text',
        `Dialogue: 0,0:00:00.00,0:10:00.00,Default,,0,0,0,,${track.title} line`,
        '',
    ].join('\n');
}

function serveSubtitle(res, rest) {
    const subtitle =
        /^[0-9a-f]{32}\/Subtitles\/(?<index>[0-9]+)\/Stream\.(?<format>vtt|ass|srt)$/.exec(rest);
    if (subtitle === null) {
        return false;
    }
    const index = Number(subtitle.groups.index);
    const { format } = subtitle.groups;
    if (format === 'vtt') {
        res.writeHead(200, { 'content-type': 'text/vtt' }).end(jfWebVtt(index));
        return true;
    }
    // The real item's layout: the route serves the file at container position k, and that file
    // is the stream Jellyfin lists at k + 1 (the external SRT at 0 is the exception). A client
    // that asks for the listed Index gets the next track's file.
    const track =
        JF_STYLED_TRACKS.find((entry) => entry.index === index + 1) ??
        JF_STYLED_TRACKS.find((entry) => entry.index === index);
    // SubRip is served as .srt.
    const served = track?.codec === 'subrip' ? 'srt' : track?.codec;
    if (track === undefined || served !== format) {
        return false;
    }
    if (format === 'ass') {
        res.writeHead(200, { 'content-type': 'text/x-ssa' }).end(jfStyledAss(track));
        return true;
    }
    res.writeHead(200, { 'content-type': 'application/x-subrip' }).end(
        `1\n00:00:00,000 --> 00:10:00,000\n${track.title} line\n`,
    );
    return true;
}

/** A playable item's files: master, variants, segments and text subtitles. */
// The styled show's font attachment: the real font file, served as the attachment index.
function serveAttachment(res, rest) {
    const attachment = /^[0-9a-f]{32}\/Attachments\/(?<index>[0-9]+)$/.exec(rest);
    const known = attachment !== null && [0, 1].includes(Number(attachment.groups.index));
    if (!known || !existsSync(JF_FONT_PATH)) {
        return false;
    }
    res.writeHead(200, {
        'content-length': statSync(JF_FONT_PATH).size,
        'content-type': 'font/ttf',
    });
    createReadStream(JF_FONT_PATH).pipe(res);
    return true;
}

function serveVideo({ mediaDir, res, rest, url }) {
    const handlers = [
        () => serveMaster(res, url, rest),
        () => serveVariant(res, rest),
        () => serveSegment(mediaDir, res, rest),
        () => serveSubtitle(res, rest),
        () => serveAttachment(res, rest),
    ];
    for (const handler of handlers) {
        if (handler()) {
            return;
        }
    }
    json(res, 404, { error: 'not found' });
}

function movieItem(id) {
    return {
        Id: id,
        ImageTags: {},
        MediaSources: [{ Id: JF_SOURCE, MediaStreams: JF_MOVIE_STREAMS }],
        Name: 'Bilingual',
        RunTimeTicks: JF_SEGMENT_SECONDS * 10_000_000,
        Type: 'Movie',
    };
}

function seasonItem(id, number) {
    return { Id: id, Name: `Season ${number}`, SeriesId: JF_SERIES, Type: 'Season' };
}

// One `/Items?ids=` answer: the series, the movie, an episode or a season.
function itemById(id) {
    if (id === JF_SERIES) {
        return { Id: id, Name: 'Show', Type: 'Series' };
    }
    if (id === JF_MOVIE) {
        return movieItem(id);
    }
    const episode = JF_EPISODES.find((item) => item.Id === id);
    if (episode !== undefined) {
        return jfEpisodeItem(episode);
    }
    const season = JF_SEASONS[id];
    return season === undefined ? null : seasonItem(id, season.number);
}

function serveImage({ path, res }) {
    const image = /^\/Items\/[0-9a-f]{32}\/Images\/Primary$/.test(path);
    if (!image) {
        return false;
    }
    res.writeHead(200, { 'content-type': 'image/png' }).end(JF_PNG);
    return true;
}

function serveEpisodes({ path, res, url }) {
    if (!/^\/Shows\/[0-9a-f]{32}\/Episodes$/.test(path)) {
        return false;
    }
    const season = url.searchParams.get('SeasonId');
    const items = JF_EPISODES.filter(
        (item) =>
            !JF_TRACK_CASES.has(item.Id) &&
            (season === null || JF_SEASONS[season]?.number === item.ParentIndexNumber),
    ).map((item) => withoutSubtitles(item));
    json(res, 200, { Items: items, TotalRecordCount: items.length });
    return true;
}

function serveVideoPath({ mediaDir, path, res, url }) {
    if (!path.startsWith('/Videos/')) {
        return false;
    }
    const video = /^\/Videos\/[0-9a-f]{32}\//.exec(path);
    if (video === null) {
        return false;
    }
    serveVideo({ mediaDir, res, rest: path.slice(video[0].length), url });
    return true;
}

// Jellyfin 12.4 refuses the single-item path without a user id, which an
// API key never has; the server must use the list query below.
function rejectItemPath({ path, res }) {
    if (!/^\/Items\/[0-9a-f]{32}$/.test(path)) {
        return false;
    }
    json(res, 400, { error: 'Error processing request.' });
    return true;
}

function serveItems({ path, res, url }) {
    if (path !== '/Items') {
        return false;
    }
    const found = itemById(url.searchParams.get('ids') ?? '');
    const items = found === null ? [] : [found];
    json(res, 200, { Items: items, TotalRecordCount: items.length });
    return true;
}

function handleJellyfinPath(context) {
    const handlers = [serveImage, serveEpisodes, serveVideoPath, rejectItemPath, serveItems];
    for (const handler of handlers) {
        if (handler(context)) {
            return;
        }
    }
    json(context.res, 404, { error: 'not found' });
}

/** Route one `/jellyfin/...` request. `host` is the fixture's own `host:port`. */
export function handleJellyfin(req, res, pathname, mediaDir, host) {
    const url = new URL(req.url ?? '/', `http://${host}`);
    if (url.searchParams.get('ApiKey') !== JELLYFIN_KEY) {
        json(res, 401, { error: 'unauthorized' });
        return;
    }
    handleJellyfinPath({
        mediaDir,
        path: pathname.slice('/jellyfin'.length),
        res,
        url,
    });
}

// Snapshot media-choice parsing: the per-item stream variants and
// caption tracks the resolver stores in the item extras, plus the viewer's
// own stored preferences from the snapshot participants map. Pure helpers;
// the preferences composable owns the socket traffic.
import type { WireMessage } from '@bakawatch/api/realtime/ws.ts';

// One selectable rendition for an item (server `mediaStreams` entries:
// `auto` for adaptive manifests, otherwise a concrete `src`).
export interface StreamChoice {
    id: string;
    label: string;
    src: string;
    height: number | null;
    adaptive: boolean;
}

// One caption track for an item (server `textTracks` entries).
export interface CaptionChoice {
    id: string;
    label: string;
    language: string | null;
    kind: string;
    isDefault: boolean;
    src: string;
}

// One audio rendition for an item (server `audioTracks` entries, default
// first). yt-dlp renditions play through the paired HLS master and the
// player switches them in place; a Jellyfin rendition carries its own
// playable `src` (a minted per-track master) and the viewer's choice swaps
// the source.
export interface AudioChoice {
    id: string;
    label: string;
    language: string | null;
    isDefault: boolean;
    // True for an auto-dubbed rendition (server `autoDubbed`).
    autoDubbed: boolean;
    // Own playable source (server `src`), null for paired renditions.
    src: string | null;
}

interface ItemMediaChoices {
    streams: StreamChoice[];
    captions: CaptionChoice[];
    audios: AudioChoice[];
    // Labels of subtitles the player cannot show (image subtitles such as
    // PGS, server `unavailableTextTracks`). Listed disabled, never selectable.
    unavailableCaptions: string[];
    defaultStreamId: string | null;
}

// The viewer's stored choice for one item (`participants[self].preferences`).
export interface StoredMediaPreference {
    streamId: string | null;
    textTrackId: string | null;
    audioTrackId: string | null;
}

function asRecord(value: unknown): Record<string, unknown> | null {
    return typeof value === 'object' && value !== null && !Array.isArray(value)
        ? (value as Record<string, unknown>)
        : null;
}

function asString(value: unknown): string | null {
    return typeof value === 'string' ? value : null;
}

function asId(value: unknown): string | null {
    return typeof value === 'string' && value.trim() !== '' ? value : null;
}

// One playlist row's media choices from the snapshot extras; unknown shapes
// yield empty lists so items without resolver output behave as before.
export function parseItemMediaChoices(raw: unknown): ItemMediaChoices {
    const record = asRecord(raw);
    const empty: ItemMediaChoices = {
        streams: [],
        captions: [],
        audios: [],
        unavailableCaptions: [],
        defaultStreamId: null,
    };
    if (!record) {
        return empty;
    }
    const streams: StreamChoice[] = [];
    const rawStreams = record.mediaStreams;
    if (Array.isArray(rawStreams)) {
        for (const entry of rawStreams) {
            const item = asRecord(entry);
            const id = item ? asId(item.id) : null;
            if (!item || !id) {
                continue;
            }
            const height =
                typeof item.height === 'number' && Number.isFinite(item.height)
                    ? item.height
                    : null;
            streams.push({
                id,
                label: asString(item.label) ?? id,
                src: asString(item.src) ?? '',
                height,
                adaptive: item.adaptive === true,
            });
        }
    }
    const captions: CaptionChoice[] = [];
    const rawTracks = record.textTracks;
    if (Array.isArray(rawTracks)) {
        for (const entry of rawTracks) {
            const item = asRecord(entry);
            const id = item ? asId(item.id) : null;
            if (!item || !id) {
                continue;
            }
            captions.push({
                id,
                label: asString(item.label) ?? id,
                language: asString(item.language),
                kind: asString(item.kind) ?? 'subtitles',
                isDefault: item.isDefault === true,
                src: asString(item.src) ?? '',
            });
        }
    }
    return {
        streams,
        captions,
        audios: parseAudioChoices(record.audioTracks),
        unavailableCaptions: parseLabels(record.unavailableTextTracks),
        defaultStreamId: asId(record.defaultStreamId),
    };
}

// Non-empty string labels of a list; anything else is skipped.
function parseLabels(raw: unknown): string[] {
    if (!Array.isArray(raw)) {
        return [];
    }
    return raw
        .filter((entry): entry is string => typeof entry === 'string' && entry.trim() !== '')
        .map((label) => label.trim());
}

// One snapshot `audioTracks` entry: server order (default first) is kept;
// unknown shapes are skipped like the caption parser above.
function parseAudioChoices(raw: unknown): AudioChoice[] {
    if (!Array.isArray(raw)) {
        return [];
    }
    const audios: AudioChoice[] = [];
    for (const entry of raw) {
        const item = asRecord(entry);
        const id = item ? asId(item.id) : null;
        if (!item || !id) {
            continue;
        }
        const src = asString(item.src);
        audios.push({
            id,
            label: asString(item.label) ?? id,
            language: asString(item.language),
            isDefault: item.isDefault === true,
            autoDubbed: item.autoDubbed === true,
            src: src !== null && src.trim() !== '' ? src : null,
        });
    }
    return audios;
}

// Stored preference for one item. Absent or cleared (`null`) keys stay null;
// malformed ids are dropped. Entries with no effective choice are skipped.
function parseStoredPreference(raw: unknown): StoredMediaPreference | null {
    const record = asRecord(raw);
    if (!record) {
        return null;
    }
    const streamId = typeof record.streamId === 'string' ? asId(record.streamId) : null;
    const textTrackId = typeof record.textTrackId === 'string' ? asId(record.textTrackId) : null;
    const audioTrackId = typeof record.audioTrackId === 'string' ? asId(record.audioTrackId) : null;
    if (streamId === null && textTrackId === null && audioTrackId === null) {
        return null;
    }
    return { streamId, textTrackId, audioTrackId };
}

// The snapshot carries every participant's stored preferences flattened on
// their entry (`participants` id-keyed map or array, same as the names).
// Returns only the current viewer's map, keyed by item id.
export function parseOwnPreferences(
    frame: WireMessage,
    selfUid: string | null,
): Map<string, StoredMediaPreference> {
    const stored = new Map<string, StoredMediaPreference>();
    if (!selfUid) {
        return stored;
    }
    const raw = frame.participants;
    let entry: unknown = null;
    if (Array.isArray(raw)) {
        entry = raw.find((participant) => asRecord(participant)?.userId === selfUid) ?? null;
    } else {
        entry = asRecord(raw)?.[selfUid] ?? null;
    }
    const preferences = asRecord(entry)?.preferences;
    const map = asRecord(preferences);
    if (!map) {
        return stored;
    }
    for (const [itemId, rawPref] of Object.entries(map)) {
        const parsed = parseStoredPreference(rawPref);
        if (parsed) {
            stored.set(itemId, parsed);
        }
    }
    return stored;
}

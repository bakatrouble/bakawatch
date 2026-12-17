// Playlist message parsing: pure readers for the
// playlist:* preview/import round-trips, snapshot rows, and room:error
// text. Extracted from usePlaylist so the composable only owns the socket
// subscription plus the preview/import round-trip state; every helper here
// is re-exported through usePlaylist.

import type { WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { type ChapterMark, parseChapters } from '@bakawatch/player/chapters.ts';
import { type SponsorMark, parseSponsorSegments } from '@bakawatch/player/sponsorblock.ts';

export interface PlaylistPreviewEntry {
    entryId: string;
    index: number;
    title: string;
    durationSeconds: number | null;
    isLive: boolean;
    duplicate: boolean;
    unavailable: string | null;
    // Minted proxy URL of the entry's thumbnail; null when it has none.
    thumbnailUrl: string | null;
}

export interface PlaylistPreviewState {
    previewId: string;
    entries: PlaylistPreviewEntry[];
    truncated: boolean;
    totalCount: number | null;
}

export interface PlaylistImportIssue {
    entryId: string;
    reason: string;
}

export interface PlaylistImportResult {
    added: string[];
    skipped: PlaylistImportIssue[];
    failed: PlaylistImportIssue[];
}

// One playlist row as seen in room:snapshot: the core camelCase fields plus
// the flattened extras (ingestError, isLive, thumbnailUrl) the server keeps
// in `extra`.
export interface PlaylistSnapshotItem {
    id: string;
    name: string;
    ingestStatus: string;
    ingestError: string | null;
    // Known length in seconds; absent or null until the server or a player knows it.
    durationSeconds?: number | null;
    isLive: boolean;
    sourceUrl: string;
    playableUrl: string;
    // Server-grabbed frame for non-YouTube videos; absent until
    // the generation finishes.
    thumbnailUrl: string | null;
    // Channel/uploader display name stamped by the resolver; null when the
    // extractor reported none. The header shows it after the room title.
    author: string | null;
    // Local-file MIME from the server's flattened `localMimeType` extra
    // (extensionless range-route URLs need it for the player source type).
    mimeType: string | null;
    // Resolver chapters of the item; empty when there are fewer than two.
    chapters: ChapterMark[];
    // SponsorBlock segments of the item, without the room's modes:
    // the room settings decide what shows (see visibleSponsorMarks).
    sponsorSegments: Omit<SponsorMark, 'mode'>[];
}

function asRecord(value: unknown): Record<string, unknown> | null {
    return typeof value === 'object' && value !== null ? (value as Record<string, unknown>) : null;
}

function asString(value: unknown): string | null {
    return typeof value === 'string' ? value : null;
}

function asFiniteNumber(value: unknown): number | null {
    return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

// The inline `payload` object the server nests S2C fields under; null when
// the frame carries fields top-level (forward-compatible either way).
export function messagePayload(message: WireMessage): Record<string, unknown> | null {
    return asRecord((message as Record<string, unknown>).payload);
}

// Merge the nested payload over the top-level frame so the defensive
// readers below and in the room page accept both shapes.
export function unwrapPayload(message: WireMessage): WireMessage {
    const payload = messagePayload(message);
    return payload ? { ...message, ...payload } : message;
}

function parsePreviewEntry(raw: unknown, fallbackIndex: number): PlaylistPreviewEntry | null {
    const record = asRecord(raw);
    if (!record) {
        return null;
    }
    const entryId = asString(record.entryId);
    const title = asString(record.title);
    if (!entryId || !title) {
        return null;
    }
    const index = asFiniteNumber(record.index);
    return {
        duplicate: record.duplicate === true,
        durationSeconds: asFiniteNumber(record.durationSeconds),
        entryId,
        index: index === null ? fallbackIndex : Math.floor(index),
        isLive: record.isLive === true,
        thumbnailUrl: asString(record.thumbnailUrl),
        title,
        unavailable: asString(record.unavailable),
    };
}

// playlist:preview:result {previewId, entries[], truncated, totalCount}.
// totalCount is the listed size before the import cap; null for an older
// server that omits it.
export function parsePlaylistPreview(message: WireMessage): PlaylistPreviewState | null {
    const frame = unwrapPayload(message);
    if (frame.type !== 'playlist:preview:result') {
        return null;
    }
    const previewId = asString(frame.previewId);
    const rawEntries = Array.isArray(frame.entries) ? frame.entries : null;
    if (!previewId || !rawEntries) {
        return null;
    }
    const entries: PlaylistPreviewEntry[] = [];
    rawEntries.forEach((raw, position) => {
        const entry = parsePreviewEntry(raw, position);
        if (entry) {
            entries.push(entry);
        }
    });
    return {
        entries,
        previewId,
        totalCount: asFiniteNumber(frame.totalCount),
        truncated: frame.truncated === true,
    };
}

// One snapshot playlist row, tolerant of missing extras. The name may be
// empty while metadata is fetching; the row label falls back to
// the URL, so the id alone is required here.
export function parseSnapshotItem(raw: unknown): PlaylistSnapshotItem | null {
    const record = asRecord(raw);
    if (!record) {
        return null;
    }
    const id = asString(record.id);
    if (!id) {
        return null;
    }
    const name = asString(record.name) ?? '';
    return {
        author: asString(record.author),
        chapters: parseChapters(record.chapters),
        durationSeconds: asFiniteNumber(record.durationSeconds),
        id,
        ingestError: asString(record.ingestError),
        ingestStatus: asString(record.ingestStatus) ?? '',
        isLive: record.isLive === true,
        mimeType: asString(record.localMimeType),
        name,
        playableUrl: asString(record.playableUrl) ?? '',
        sourceUrl: asString(record.sourceUrl) ?? '',
        sponsorSegments: parseSponsorSegments(record.sponsorSegments),
        thumbnailUrl: asString(record.thumbnailUrl),
    };
}

// room:error carries {code, reason?} inside payload.
export function parseRoomErrorText(message: WireMessage): string | null {
    const frame = unwrapPayload(message);
    if (frame.type !== 'room:error') {
        return null;
    }
    const code = asString(frame.code) ?? 'room-error';
    const reason = asString(frame.reason) ?? asString(frame.message) ?? '';
    return reason === '' ? code : `${code}: ${reason}`;
}

// room:error codes a playlist:preview request can be answered with: the
// preview's own failures (invalid_payload, ssrf_blocked, preview_timeout,
// resolve_failed, not_a_playlist) and the per-message limit (rate_limited).
// room:error carries no request id, so these codes are the only attribution.
const PREVIEW_ERROR_CODES: ReadonlySet<string> = new Set([
    'invalid_payload',
    'not_a_playlist',
    'preview_timeout',
    'rate_limited',
    'resolve_failed',
    'ssrf_blocked',
]);

// Whether a room:error can be the answer to a pending playlist:preview.
export function isPreviewRoomError(message: WireMessage): boolean {
    const frame = unwrapPayload(message);
    const code = asString(frame.code);
    return frame.type === 'room:error' && code !== null && PREVIEW_ERROR_CODES.has(code);
}

// Snapshot playlist rows, dropping malformed entries. The server nests the
// playlist under `state.playlist`; accept the old flat shape too.
export function parseSnapshotItems(frame: WireMessage): PlaylistSnapshotItem[] {
    const rawList = pickRawList(frame);
    if (!rawList) {
        return [];
    }
    const items: PlaylistSnapshotItem[] = [];
    for (const raw of rawList) {
        const parsed = parseSnapshotItem(raw);
        if (parsed) {
            items.push(parsed);
        }
    }
    return items;
}

function pickRawList(frame: WireMessage): unknown[] | null {
    if (Array.isArray(frame.playlist)) {
        return frame.playlist;
    }
    const state = asRecord(frame.state);
    if (state && Array.isArray(state.playlist)) {
        return state.playlist;
    }
    return null;
}

function addParticipantNames(names: Map<string, string>, raw: unknown[]): void {
    for (const participant of raw) {
        const record = asRecord(participant);
        const userId = record ? asString(record.userId) : null;
        const username = record ? asString(record.username) : null;
        if (userId && username) {
            names.set(userId, username);
        }
    }
}

function addMapNames(names: Map<string, string>, raw: unknown): void {
    const map = asRecord(raw);
    if (!map) {
        return;
    }
    for (const [userId, entry] of Object.entries(map)) {
        const username = asRecord(entry)?.username;
        if (typeof username === 'string' && username !== '') {
            names.set(userId, username);
        }
    }
}

// Display names keyed by user id from a snapshot frame: the server sends an
// id-keyed map, the generated contract an array; accept both.
export function snapshotDisplayNames(frame: WireMessage): Map<string, string> {
    const names = new Map<string, string>();
    const raw = frame.participants;
    if (Array.isArray(raw)) {
        addParticipantNames(names, raw);
    } else {
        addMapNames(names, raw);
    }
    return names;
}

// One playlist row's display state: the label falls back to the
// URL while metadata is fetching, the status text is loading while
// resolving and the ingest error when failed, and thumbnail/duration stay
// hidden until the item is ready. Pure: the panel renders from this.
export interface PlaylistRowView {
    label: string;
    statusKind: 'ready' | 'resolving' | 'refreshing' | 'error' | 'unknown';
    statusText: string;
    showThumbnail: boolean;
    showDuration: boolean;
}

export interface PlaylistRowInput {
    name?: string | null;
    ingestStatus?: string | null;
    ingestError?: string | null;
    sourceUrl?: string | null;
    playableUrl?: string | null;
}

function nonBlank(value: string | null | undefined): string | null {
    if (typeof value !== 'string') {
        return null;
    }
    const trimmed = value.trim();
    return trimmed === '' ? null : trimmed;
}

export function describePlaylistRow(item: PlaylistRowInput | null | undefined): PlaylistRowView {
    const label =
        nonBlank(item?.name) ?? nonBlank(item?.sourceUrl) ?? nonBlank(item?.playableUrl) ?? '';
    const status = nonBlank(item?.ingestStatus) ?? '';
    // A refreshing item stays playable: the server re-resolves its expired link.
    if (status === 'ready' || status === 'refreshing') {
        return {
            label,
            showDuration: true,
            showThumbnail: true,
            statusKind: status,
            statusText: status === 'ready' ? 'ready' : 'Refreshing link...',
        };
    }
    if (status === 'resolving') {
        return {
            label,
            showDuration: false,
            showThumbnail: false,
            statusKind: 'resolving',
            statusText: 'Resolving...',
        };
    }
    if (status === 'error') {
        return {
            label,
            showDuration: false,
            showThumbnail: false,
            statusKind: 'error',
            statusText: nonBlank(item?.ingestError) ?? 'error',
        };
    }
    return {
        label,
        showDuration: false,
        showThumbnail: false,
        statusKind: 'unknown',
        statusText: status === '' ? 'unknown' : status,
    };
}

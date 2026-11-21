// Playlist message parsing (PLAN §2.3, §2.9): pure readers for the
// playlist:* preview/import round-trips, snapshot rows, and room:error
// text. Extracted from usePlaylist so the composable only owns the socket
// subscription plus the preview/import round-trip state; every helper here
// is re-exported through usePlaylist so existing imports keep working.
import type { WireMessage } from '../realtime/ws';

export interface PlaylistPreviewEntry {
    entryId: string;
    index: number;
    title: string;
    durationSeconds: number | null;
    isLive: boolean;
    duplicate: boolean;
    unavailable: string | null;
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
    isLive: boolean;
    sourceUrl: string;
    playableUrl: string;
    // Server-grabbed frame for non-YouTube videos (SYNC-147); absent until
    // the generation finishes.
    thumbnailUrl: string | null;
    // Channel/uploader display name stamped by the resolver; null when the
    // extractor reported none. The header shows it after the room title.
    author: string | null;
    // Local-file MIME from the server's flattened `localMimeType` extra
    // (extensionless range-route URLs need it for the player source type).
    mimeType: string | null;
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
        entryId,
        index: index === null ? fallbackIndex : Math.floor(index),
        title,
        durationSeconds: asFiniteNumber(record.durationSeconds),
        isLive: record.isLive === true,
        duplicate: record.duplicate === true,
        unavailable: asString(record.unavailable),
    };
}

// playlist:preview:result {previewId, entries[], truncated} (PLAN §2.9).
// The server sends no totalCount; the mock shape may carry one.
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
        previewId,
        entries,
        truncated: frame.truncated === true,
        totalCount: asFiniteNumber(frame.totalCount),
    };
}

function parseIssue(raw: unknown): PlaylistImportIssue | null {
    const record = asRecord(raw);
    if (!record) {
        return null;
    }
    const entryId = asString(record.entryId);
    const reason = asString(record.reason);
    return entryId && reason ? { entryId, reason } : null;
}

// playlist:import:result {outcome: {added[], skipped[], failed[]}} (PLAN §2.9).
// The server nests the per-entry outcome under `outcome`; accept the old
// flat shape too so mixed deploys still parse.
export function parsePlaylistImportResult(message: WireMessage): PlaylistImportResult | null {
    const frame = unwrapPayload(message);
    if (frame.type !== 'playlist:import:result') {
        return null;
    }
    const outcome = asRecord(frame.outcome) ?? frame;
    if (
        !Array.isArray(outcome.added) ||
        !Array.isArray(outcome.skipped) ||
        !Array.isArray(outcome.failed)
    ) {
        return null;
    }
    const added: string[] = [];
    for (const raw of outcome.added) {
        if (typeof raw === 'string') {
            added.push(raw);
            continue;
        }
        const record = asRecord(raw);
        const entryId = record ? asString(record.entryId) : null;
        if (entryId) {
            added.push(entryId);
        }
    }
    const skipped: PlaylistImportIssue[] = [];
    for (const raw of outcome.skipped as unknown[]) {
        const issue = parseIssue(raw);
        if (issue) {
            skipped.push(issue);
        }
    }
    const failed: PlaylistImportIssue[] = [];
    for (const raw of outcome.failed as unknown[]) {
        const issue = parseIssue(raw);
        if (issue) {
            failed.push(issue);
        }
    }
    return { added, skipped, failed };
}

// One snapshot playlist row, tolerant of missing extras. The name may be
// empty while metadata is fetching (SYNC-148); the row label falls back to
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
        id,
        name,
        ingestStatus: asString(record.ingestStatus) ?? '',
        ingestError: asString(record.ingestError),
        isLive: record.isLive === true,
        sourceUrl: asString(record.sourceUrl) ?? '',
        playableUrl: asString(record.playableUrl) ?? '',
        thumbnailUrl: asString(record.thumbnailUrl),
        author: asString(record.author),
        mimeType: asString(record.localMimeType),
    };
}

// room:error carries {code, reason?} inside payload (PLAN §2.3).
export function parseRoomErrorText(message: WireMessage): string | null {
    const frame = unwrapPayload(message);
    if (frame.type !== 'room:error') {
        return null;
    }
    const code = asString(frame.code) ?? 'room-error';
    const reason = asString(frame.reason) ?? asString(frame.message) ?? '';
    return reason === '' ? code : `${code}: ${reason}`;
}

// Snapshot playlist rows, dropping malformed entries. The server nests the
// playlist under `state.playlist`; accept the old flat shape too.
export function parseSnapshotItems(frame: WireMessage): PlaylistSnapshotItem[] {
    const state = asRecord(frame.state);
    const rawList = Array.isArray(frame.playlist)
        ? frame.playlist
        : state && Array.isArray(state.playlist)
          ? state.playlist
          : null;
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

// Display names keyed by user id from a snapshot frame: the server sends an
// id-keyed map, the generated contract an array; accept both.
export function snapshotDisplayNames(frame: WireMessage): Map<string, string> {
    const names = new Map<string, string>();
    const raw = frame.participants;
    if (Array.isArray(raw)) {
        for (const participant of raw) {
            const record = asRecord(participant);
            const userId = record ? asString(record.userId) : null;
            const username = record ? asString(record.username) : null;
            if (userId && username) {
                names.set(userId, username);
            }
        }
        return names;
    }
    const map = asRecord(raw);
    if (map) {
        for (const [userId, entry] of Object.entries(map)) {
            const username = asRecord(entry)?.username;
            if (typeof username === 'string' && username !== '') {
                names.set(userId, username);
            }
        }
    }
    return names;
}

// One playlist row's display state (SYNC-148): the label falls back to the
// URL while metadata is fetching, the status text is loading while
// resolving and the ingest error when failed, and thumbnail/duration stay
// hidden until the item is ready. Pure: the panel renders from this.
export interface PlaylistRowView {
    label: string;
    statusKind: 'ready' | 'resolving' | 'error' | 'unknown';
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
    if (status === 'ready') {
        return {
            label,
            statusKind: 'ready',
            statusText: 'ready',
            showThumbnail: true,
            showDuration: true,
        };
    }
    if (status === 'resolving') {
        return {
            label,
            statusKind: 'resolving',
            statusText: 'Resolving…',
            showThumbnail: false,
            showDuration: false,
        };
    }
    if (status === 'error') {
        return {
            label,
            statusKind: 'error',
            statusText: nonBlank(item?.ingestError) ?? 'error',
            showThumbnail: false,
            showDuration: false,
        };
    }
    return {
        label,
        statusKind: 'unknown',
        statusText: status === '' ? 'unknown' : status,
        showThumbnail: false,
        showDuration: false,
    };
}

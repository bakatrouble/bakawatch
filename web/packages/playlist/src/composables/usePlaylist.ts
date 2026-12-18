// Playlist controller: the preview round-trip over the
// W03 RoomSocket plus the playlist mutations over REST. The room page owns
// one instance and passes it to PlaylistPanel (which opens the import
// dialog); both components stay presentational. Every inbound type
// is routed through the W03 client subscription here.
//
// The REST answers are ignored: the server fans out room:snapshot to the
// room's sockets after every mutation, and the room page's snapshot
// subscription stays the source of truth.
//
// Pure message parsing lives in ./playlistMessages (re-exported below);
// this module owns the socket subscription and the preview/import state.

import {
    addPlaylistUrl,
    importPlaylist,
    movePlaylistItem,
    removePlaylistItem,
    retryPlaylistItem,
} from '@bakawatch/api/http/playlist.ts';
import type { RoomSocket, SocketStatus, WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { ApiError } from '@bakawatch/api/types.ts';
import { guardedAsync } from '@bakawatch/shared/utils/guard.ts';
import { type Ref, onUnmounted, ref, watch } from 'vue';

import {
    type PlaylistImportResult,
    type PlaylistPreviewState,
    isPreviewRoomError,
    parsePlaylistPreview,
    parseRoomErrorText,
} from './playlistMessages';

export type {
    PlaylistImportIssue,
    PlaylistImportResult,
    PlaylistPreviewEntry,
    PlaylistPreviewState,
    PlaylistRowInput,
    PlaylistRowView,
    PlaylistSnapshotItem,
} from './playlistMessages';
export {
    describePlaylistRow,
    messagePayload,
    parsePlaylistPreview,
    parseRoomErrorText,
    parseSnapshotItem,
    parseSnapshotItems,
    snapshotDisplayNames,
    unwrapPayload,
} from './playlistMessages';

// (Message types live in ./playlistMessages; re-exported above.)

// (Message parsing lives in ./playlistMessages; re-exported above.)

interface PlaylistState {
    socket: RoomSocket;
    getRoomId: () => string;
    notifyFailure: (description: string) => void;
    preview: Ref<PlaylistPreviewState | null>;
    previewPending: Ref<boolean>;
    previewError: Ref<string>;
    importResult: Ref<PlaylistImportResult | null>;
    importPending: Ref<boolean>;
    importError: Ref<string>;
    addError: Ref<string>;
}

type ImportOutcome = Awaited<ReturnType<typeof importPlaylist>>['outcome'];

function send(state: PlaylistState, type: string, fields: Record<string, unknown>): boolean {
    return state.socket.send({ roomId: state.getRoomId(), type, ...fields });
}

// Text for a failed REST action: the server's reason when the answer
// carried one (ApiError), otherwise a generic line.
function failureText(error: unknown): string {
    return error instanceof ApiError ? error.message : 'Something went wrong.';
}

function reportFailure(state: PlaylistState, action: string, error: unknown): void {
    console.error(`playlist ${action} failed`, error);
    state.notifyFailure(failureText(error));
}

function onPreviewResult(state: PlaylistState, message: WireMessage): void {
    // Only an answer to a preview this controller asked for: a late reply
    // after the room changed (or after a dismiss) must not reopen the dialog.
    if (!state.previewPending.value) {
        return;
    }
    const parsed = parsePlaylistPreview(message);
    if (!parsed) {
        return;
    }
    state.preview.value = parsed;
    state.previewError.value = '';
    state.previewPending.value = false;
    state.importResult.value = null;
    state.importError.value = '';
}

// Attribute a room:error to the in-flight preview round-trip, if any: only a
// code the preview can answer with (see isPreviewRoomError). Other errors still
// reach the room page's own subscription.
function onRoomError(state: PlaylistState, message: WireMessage): void {
    if (!state.previewPending.value || !isPreviewRoomError(message)) {
        return;
    }
    const text = parseRoomErrorText(message) ?? 'room-error';
    state.previewError.value = text;
    state.previewPending.value = false;
}

// The preview answer rides the socket. Once the socket drops, the answer can
// be lost for good, so a pending preview ends with a retry hint.
function onSocketStatus(state: PlaylistState, status: SocketStatus): void {
    if (!state.previewPending.value || (status !== 'reconnecting' && status !== 'closed')) {
        return;
    }
    state.previewPending.value = false;
    state.previewError.value = 'Preview did not arrive. Try again.';
}

// playlist:preview {url}.
function requestPreview(state: PlaylistState, url: string): boolean {
    if (url.trim() === '') {
        return false;
    }
    resetPreviewFeedback(state);
    state.previewPending.value = true;
    if (!send(state, 'playlist:preview', { url: url.trim() })) {
        state.previewPending.value = false;
        state.previewError.value = 'Not connected.';
        return false;
    }
    return true;
}

function resetPreviewFeedback(state: PlaylistState): void {
    state.previewError.value = '';
    state.importResult.value = null;
    state.importError.value = '';
}

// POST /api/rooms/{id}/playlist/import {previewId, entryIds[]} —
// the per-entry outcome lands in the REST answer.
async function confirmImport(
    state: PlaylistState,
    previewId: string,
    entryIds: string[],
): Promise<boolean> {
    if (previewId === '' || entryIds.length === 0) {
        return false;
    }
    return runImport(state, previewId, entryIds);
}

async function runImport(
    state: PlaylistState,
    previewId: string,
    entryIds: string[],
): Promise<boolean> {
    const roomId = state.getRoomId();
    state.importError.value = '';
    state.importPending.value = true;
    return guardedAsync<boolean>(
        async () => {
            const response = await importPlaylist(roomId, previewId, entryIds);
            // The answer of a room this page has left must not show on the new one.
            if (state.getRoomId() === roomId) {
                applyImportOutcome(state, response.outcome);
            }
            return true;
        },
        (error) => {
            if (state.getRoomId() === roomId) {
                state.importError.value =
                    error instanceof ApiError ? error.message : 'Import failed.';
                state.importPending.value = false;
            }
            return false;
        },
    );
}

function applyImportOutcome(state: PlaylistState, outcome: ImportOutcome): void {
    state.importResult.value = {
        added: outcome.added.map((item) => item.itemId),
        failed: outcome.failed,
        skipped: outcome.skipped,
    };
    state.importError.value = '';
    state.importPending.value = false;
}

// Dismiss the import dialog: drop any preview, result, and
// in-flight error state so the next Add Media starts clean.
function clearPreview(state: PlaylistState): void {
    state.preview.value = null;
    state.previewPending.value = false;
    state.previewError.value = '';
    state.importResult.value = null;
    state.importPending.value = false;
    state.importError.value = '';
}

// The room changed: nothing from the room being left stays on screen.
function resetRoomFeedback(state: PlaylistState): void {
    clearPreview(state);
    state.addError.value = '';
}

// POST /api/rooms/{id}/playlist/items {url} — single-URL add,
// owner/co-host only. The snapshot fan-out renders the new row. A
// series or season link answers playlist-preview-required: it opens the
// import preview instead (the input keeps the pasted link).
async function addUrl(state: PlaylistState, url: string): Promise<boolean> {
    if (url.trim() === '') {
        return false;
    }
    const roomId = state.getRoomId();
    state.addError.value = '';
    return guardedAsync(
        async () => {
            await addPlaylistUrl(roomId, url.trim());
            return true;
        },
        (error) => (state.getRoomId() === roomId ? handleAddError(state, url, error) : false),
    );
}

function handleAddError(state: PlaylistState, url: string, error: unknown): boolean {
    if (error instanceof ApiError && error.code === 'playlist-preview-required') {
        requestPreview(state, url.trim());
        return false;
    }
    state.addError.value = failureText(error);
    return false;
}

// playlist:advance {itemId, reason} — the only playing-item switch
// Skip from the panel, ended from end-of-media.
function advanceItem(state: PlaylistState, itemId: string, reason: 'skip' | 'ended'): boolean {
    return itemId === '' || (reason !== 'skip' && reason !== 'ended')
        ? false
        : send(state, 'playlist:advance', { itemId, reason });
}

// POST /api/rooms/{id}/playlist/items/{itemId}/move {toIndex} —
// up/down buttons, no drag and drop.
async function moveItem(state: PlaylistState, itemId: string, to: number): Promise<boolean> {
    if (itemId === '' || !Number.isInteger(to) || to < 0) {
        return false;
    }
    return guardedAsync(
        async () => {
            await movePlaylistItem(state.getRoomId(), itemId, to);
            return true;
        },
        (error) => {
            reportFailure(state, 'move', error);
            return false;
        },
    );
}

// DELETE /api/rooms/{id}/playlist/items/{itemId}.
async function removeItem(state: PlaylistState, itemId: string): Promise<boolean> {
    if (itemId === '') {
        return false;
    }
    return guardedAsync(
        async () => {
            await removePlaylistItem(state.getRoomId(), itemId);
            return true;
        },
        (error) => {
            reportFailure(state, 'remove', error);
            return false;
        },
    );
}

// POST /api/rooms/{id}/playlist/items/{itemId}/retry — back to resolving
// so the resolver runs again.
async function retryItem(state: PlaylistState, itemId: string): Promise<boolean> {
    if (itemId === '') {
        return false;
    }
    return guardedAsync(
        async () => {
            await retryPlaylistItem(state.getRoomId(), itemId);
            return true;
        },
        (error) => {
            reportFailure(state, 'retry', error);
            return false;
        },
    );
}

function dispose(unsubscribers: (() => void)[]): void {
    for (const unsubscribe of unsubscribers) {
        unsubscribe();
    }
}

// `notifyFailure` shows a failed row action (the room-error toast in the room
// page); the add form reports through `addError` instead.
export function usePlaylist(
    socket: RoomSocket,
    getRoomId: () => string,
    notifyFailure: (description: string) => void,
) {
    const state: PlaylistState = {
        addError: ref(''),
        getRoomId,
        importError: ref(''),
        importPending: ref(false),
        importResult: ref<PlaylistImportResult | null>(null),
        notifyFailure,
        preview: ref<PlaylistPreviewState | null>(null),
        previewError: ref(''),
        previewPending: ref(false),
        socket,
    };

    const offPreview = socket.on('playlist:preview:result', (message) =>
        onPreviewResult(state, message),
    );
    const offError = socket.on('room:error', (message) => onRoomError(state, message));
    const offStatus = socket.onStatus((status) => onSocketStatus(state, status));
    onUnmounted(() => dispose([offPreview, offError, offStatus]));
    // Preview, import and add feedback belong to the room they were made in.
    watch(getRoomId, () => resetRoomFeedback(state));

    return {
        addError: state.addError,
        addUrl: (url: string) => addUrl(state, url),
        advanceItem: (itemId: string, reason: 'skip' | 'ended') =>
            advanceItem(state, itemId, reason),
        clearPreview: () => clearPreview(state),
        confirmImport: (previewId: string, entryIds: string[]) =>
            confirmImport(state, previewId, entryIds),
        importError: state.importError,
        importPending: state.importPending,
        importResult: state.importResult,
        moveItem: (itemId: string, to: number) => moveItem(state, itemId, to),
        preview: state.preview,
        previewError: state.previewError,
        previewPending: state.previewPending,
        removeItem: (itemId: string) => removeItem(state, itemId),
        requestPreview: (url: string) => requestPreview(state, url),
        retryItem: (itemId: string) => retryItem(state, itemId),
    };
}

export type PlaylistController = ReturnType<typeof usePlaylist>;

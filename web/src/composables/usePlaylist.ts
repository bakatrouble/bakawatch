// Playlist WS controller (PLAN §2.3, §2.9): the preview/import round-trips
// plus the playlist:* mutation senders, over the W03 RoomSocket. The room
// page owns one instance and passes it to PlaylistPanel (which renders the
// inline import section); both components stay presentational. Every
// inbound type is routed through the W03 client subscription here.
//
// Pure message parsing lives in ./playlistMessages (re-exported below so
// existing imports keep working); this module owns the socket subscription
// and the preview/import round-trip state.
import { onUnmounted, ref } from 'vue';
import type { RoomSocket, WireMessage } from '../realtime/ws';
import type {
    PlaylistImportIssue,
    PlaylistImportResult,
    PlaylistPreviewEntry,
    PlaylistPreviewState,
    PlaylistRowInput,
    PlaylistRowView,
    PlaylistSnapshotItem,
} from './playlistMessages';
import {
    describePlaylistRow,
    messagePayload,
    parsePlaylistImportResult,
    parsePlaylistPreview,
    parseRoomErrorText,
    parseSnapshotItem,
    parseSnapshotItems,
    snapshotDisplayNames,
    unwrapPayload,
} from './playlistMessages';

export type {
    PlaylistImportIssue,
    PlaylistImportResult,
    PlaylistPreviewEntry,
    PlaylistPreviewState,
    PlaylistRowInput,
    PlaylistRowView,
    PlaylistSnapshotItem,
};
export {
    describePlaylistRow,
    messagePayload,
    parsePlaylistImportResult,
    parsePlaylistPreview,
    parseRoomErrorText,
    parseSnapshotItem,
    parseSnapshotItems,
    snapshotDisplayNames,
    unwrapPayload,
};

// (Message types live in ./playlistMessages; re-exported above.)

// (Message parsing lives in ./playlistMessages; re-exported above.)

export function usePlaylist(socket: RoomSocket, getRoomId: () => string) {
    const preview = ref<PlaylistPreviewState | null>(null);
    const previewPending = ref(false);
    const previewError = ref('');
    const importResult = ref<PlaylistImportResult | null>(null);
    const importPending = ref(false);
    const importError = ref('');

    function send(type: string, fields: Record<string, unknown>): boolean {
        return socket.send({ type, roomId: getRoomId(), ...fields });
    }

    function onPreviewResult(message: WireMessage): void {
        const parsed = parsePlaylistPreview(message);
        if (!parsed) {
            return;
        }
        preview.value = parsed;
        previewError.value = '';
        previewPending.value = false;
        importResult.value = null;
        importError.value = '';
    }

    function onImportResult(message: WireMessage): void {
        const parsed = parsePlaylistImportResult(message);
        if (!parsed) {
            return;
        }
        importResult.value = parsed;
        importError.value = '';
        importPending.value = false;
    }

    // Attribute a room:error to the in-flight preview/import round-trip, if
    // any. Unrelated errors still reach the room page's own subscription.
    function onRoomError(message: WireMessage): void {
        if (!previewPending.value && !importPending.value) {
            return;
        }
        const text = parseRoomErrorText(message) ?? 'room-error';
        if (previewPending.value) {
            previewError.value = text;
            previewPending.value = false;
        }
        if (importPending.value) {
            importError.value = text;
            importPending.value = false;
        }
    }

    const offPreview = socket.on('playlist:preview:result', onPreviewResult);
    const offImport = socket.on('playlist:import:result', onImportResult);
    const offError = socket.on('room:error', onRoomError);

    function dispose(): void {
        offPreview();
        offImport();
        offError();
    }

    onUnmounted(dispose);

    // playlist:preview {url} (PLAN §2.9 step 2).
    function requestPreview(url: string): boolean {
        if (url.trim() === '') {
            return false;
        }
        previewError.value = '';
        importResult.value = null;
        importError.value = '';
        previewPending.value = true;
        if (!send('playlist:preview', { url: url.trim() })) {
            previewPending.value = false;
            previewError.value = 'Not connected.';
            return false;
        }
        return true;
    }

    // playlist:import {previewId, entryIds[]} (PLAN §2.9 step 5).
    function confirmImport(previewId: string, entryIds: string[]): boolean {
        if (previewId === '' || entryIds.length === 0) {
            return false;
        }
        importError.value = '';
        importPending.value = true;
        if (!send('playlist:import', { previewId, entryIds })) {
            importPending.value = false;
            importError.value = 'Not connected.';
            return false;
        }
        return true;
    }

    // Dismiss the inline import section: drop any preview, result, and
    // in-flight error state so the next Add Media starts clean.
    function clearPreview(): void {
        preview.value = null;
        previewPending.value = false;
        previewError.value = '';
        importResult.value = null;
        importPending.value = false;
        importError.value = '';
    }

    // playlist:add:url {url, name?} — single-URL add, owner/moderator only.
    function addUrl(url: string): boolean {
        return url.trim() === '' ? false : send('playlist:add:url', { url: url.trim() });
    }

    // playlist:select {index} — removed (SYNC-144): the playlist is a
    // queue and row clicks must never switch the playing item (the server
    // rejects select with `selection_locked`).

    // playlist:advance {itemId, reason} — the only playing-item switch
    // (SYNC-144/145/146). Skip from the panel, ended from end-of-media.
    function advanceItem(itemId: string, reason: 'skip' | 'ended'): boolean {
        return itemId === '' || (reason !== 'skip' && reason !== 'ended')
            ? false
            : send('playlist:advance', { itemId, reason });
    }

    // playlist:reorder {from, to} — up/down buttons, no drag and drop.
    function moveItem(from: number, to: number): boolean {
        if (!Number.isInteger(from) || !Number.isInteger(to) || from < 0 || to < 0 || from === to) {
            return false;
        }
        return send('playlist:reorder', { from, to });
    }

    // playlist:rename {itemId, name}.
    function renameItem(itemId: string, name: string): boolean {
        return itemId === '' || name.trim() === ''
            ? false
            : send('playlist:rename', { itemId, name });
    }

    // playlist:remove {itemId}.
    function removeItem(itemId: string): boolean {
        return itemId === '' ? false : send('playlist:remove', { itemId });
    }

    // playlist:retry {itemId} — back to resolving so the resolver runs again.
    function retryItem(itemId: string): boolean {
        return itemId === '' ? false : send('playlist:retry', { itemId });
    }

    return {
        preview,
        previewPending,
        previewError,
        importResult,
        importPending,
        importError,
        requestPreview,
        confirmImport,
        clearPreview,
        addUrl,
        advanceItem,
        moveItem,
        renameItem,
        removeItem,
        retryItem,
        dispose,
    };
}

export type PlaylistController = ReturnType<typeof usePlaylist>;

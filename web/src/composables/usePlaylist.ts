// Playlist controller (PLAN §2.3, §2.9): the preview round-trip over the
// W03 RoomSocket plus the playlist mutations over REST. The room page owns
// one instance and passes it to PlaylistPanel (which renders the inline
// import section); both components stay presentational. Every inbound type
// is routed through the W03 client subscription here.
//
// The REST answers are ignored: the server fans out room:snapshot to the
// room's sockets after every mutation, and the room page's snapshot
// subscription stays the source of truth.
//
// Pure message parsing lives in ./playlistMessages (re-exported below so
// existing imports keep working); this module owns the socket subscription
// and the preview/import state.
import { onUnmounted, ref } from 'vue';
import {
    addPlaylistLocal,
    addPlaylistUrl,
    importPlaylist,
    movePlaylistItem,
    removePlaylistItem,
    renamePlaylistItem,
    retryPlaylistItem,
} from '../api/http/playlist';
import { ApiError } from '../api/types';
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

    // Attribute a room:error to the in-flight preview round-trip, if any.
    // Unrelated errors still reach the room page's own subscription.
    function onRoomError(message: WireMessage): void {
        if (!previewPending.value) {
            return;
        }
        const text = parseRoomErrorText(message) ?? 'room-error';
        previewError.value = text;
        previewPending.value = false;
    }

    const offPreview = socket.on('playlist:preview:result', onPreviewResult);
    const offError = socket.on('room:error', onRoomError);

    function dispose(): void {
        offPreview();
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

    // POST /api/rooms/{id}/playlist/import {previewId, entryIds[]} —
    // the per-entry outcome lands in the REST answer (the socket no longer
    // emits playlist:import:result).
    async function confirmImport(previewId: string, entryIds: string[]): Promise<boolean> {
        if (previewId === '' || entryIds.length === 0) {
            return false;
        }
        importError.value = '';
        importPending.value = true;
        try {
            const response = await importPlaylist(getRoomId(), previewId, entryIds);
            const outcome =
                response.outcome ??
                (response as unknown as {
                    added: { entryId: string; itemId: string }[];
                    skipped: { entryId: string; reason: string }[];
                    failed: { entryId: string; reason: string }[];
                });
            importResult.value = {
                added: outcome.added.map((item) => item.itemId),
                skipped: outcome.skipped,
                failed: outcome.failed,
            };
            importError.value = '';
            importPending.value = false;
            return true;
        } catch (error) {
            importError.value = error instanceof ApiError ? error.message : 'Import failed.';
            importPending.value = false;
            return false;
        }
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

    // POST /api/rooms/{id}/playlist/items {url} — single-URL add,
    // owner/moderator only. The snapshot fan-out renders the new row.
    async function addUrl(url: string): Promise<boolean> {
        if (url.trim() === '') {
            return false;
        }
        try {
            await addPlaylistUrl(getRoomId(), url.trim());
            return true;
        } catch {
            return false;
        }
    }

    // POST /api/rooms/{id}/playlist/items/local — provider-held local file,
    // queued after the file is announced. Used by the local-share flow.
    async function addLocalFile(local: {
        localMediaId: string;
        name: string;
        mimeType: string;
        sizeBytes: number;
        durationSeconds?: number;
    }): Promise<boolean> {
        try {
            await addPlaylistLocal(getRoomId(), local);
            return true;
        } catch {
            return false;
        }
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

    // POST /api/rooms/{id}/playlist/items/{itemId}/move {toIndex} —
    // up/down buttons, no drag and drop.
    async function moveItem(itemId: string, to: number): Promise<boolean> {
        if (itemId === '' || !Number.isInteger(to) || to < 0) {
            return false;
        }
        try {
            await movePlaylistItem(getRoomId(), itemId, to);
            return true;
        } catch {
            return false;
        }
    }

    // POST /api/rooms/{id}/playlist/items/{itemId} {name}.
    async function renameItem(itemId: string, name: string): Promise<boolean> {
        if (itemId === '' || name.trim() === '') {
            return false;
        }
        try {
            await renamePlaylistItem(getRoomId(), itemId, name);
            return true;
        } catch {
            return false;
        }
    }

    // DELETE /api/rooms/{id}/playlist/items/{itemId}.
    async function removeItem(itemId: string): Promise<boolean> {
        if (itemId === '') {
            return false;
        }
        try {
            await removePlaylistItem(getRoomId(), itemId);
            return true;
        } catch {
            return false;
        }
    }

    // POST /api/rooms/{id}/playlist/items/{itemId}/retry — back to resolving
    // so the resolver runs again.
    async function retryItem(itemId: string): Promise<boolean> {
        if (itemId === '') {
            return false;
        }
        try {
            await retryPlaylistItem(getRoomId(), itemId);
            return true;
        } catch {
            return false;
        }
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
        addLocalFile,
        advanceItem,
        moveItem,
        renameItem,
        removeItem,
        retryItem,
        dispose,
    };
}

export type PlaylistController = ReturnType<typeof usePlaylist>;

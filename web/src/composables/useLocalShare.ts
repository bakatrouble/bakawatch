// Local-file share provider (task G08/S06): the provider
// browser holds the File in memory (no upload), probes duration with a
// hidden video element, queues it through the REST add:local route, answers the server's
// local-media:read range requests with local-media:chunk (binary G03 frame
// first, JSON base64 fallback), then sends local-media:ready. ABR
// publishing lives in useLocalAbr (composed here); the FSA handle persist
// and the reload-restore flow live in localMediaFiles plus the restore
// section below. The room page owns one instance and passes it to
// LocalShareButton; every inbound read is routed through the page's
// RoomSocket subscription here.
import { onMounted, onUnmounted, ref } from 'vue';
import { addPlaylistLocal } from '../api/http/playlist';
import { ApiError } from '../api/types';
import type { RoomSocket, WireMessage } from '../realtime/ws';
import {
    canUseFilePicker,
    type FsFileHandle,
    forgetSharedFile,
    getSharedLocalFile,
    listPersistedHandles,
    type PersistedHandleRecord,
    type PickedLocalFile,
    persistHandleBestEffort,
    pickLocalMediaFile,
    probeLocalDurationSeconds,
    queryHandlePermission,
    registerSharedFile,
    requestHandlePermission,
    resolveShareableMimeType,
} from './localMediaFiles';
import { useLocalAbr } from './useLocalAbr';
import { unwrapPayload } from './usePlaylist';

export type { PickedLocalFile };
export {
    canUseFilePicker,
    getSharedLocalFile,
    pickLocalMediaFile,
    probeLocalDurationSeconds,
    resolveShareableMimeType,
};

// G03 binary fast path: u32 BE id-len || requestId UTF-8 || raw bytes.
// Errors have no binary form (JSON {requestId, error} instead).
function encodeChunkFrame(
    requestId: string,
    bytes: Uint8Array<ArrayBufferLike>,
): Uint8Array<ArrayBuffer> {
    const id = new TextEncoder().encode(requestId);
    const frame = new Uint8Array(4 + id.length + bytes.length);
    new DataView(frame.buffer).setUint32(0, id.length);
    frame.set(id, 4);
    frame.set(bytes, 4 + id.length);
    return frame;
}

function bytesToBase64(bytes: Uint8Array): string {
    let binary = '';
    const CHUNK = 0x8000;
    for (let offset = 0; offset < bytes.length; offset += CHUNK) {
        binary += String.fromCharCode(...bytes.subarray(offset, offset + CHUNK));
    }
    return btoa(binary);
}

export interface LocalShareResult {
    ok: boolean;
    localMediaId: string | null;
    error: string | null;
}

export interface RestoreCandidate {
    localMediaId: string;
    filename: string;
}

export function useLocalShare(
    socket: RoomSocket,
    getRoomId: () => string,
    getSelfUid: () => string | null,
) {
    const sharing = ref(false);
    const shareError = ref('');
    const lastSharedId = ref<string | null>(null);
    // Reload-restore flow: persisted FSA handles from IndexedDB
    // need a fresh user gesture (requestPermission) before this tab can
    // answer range reads again.
    const restoreCandidates = ref<RestoreCandidate[]>([]);
    const restoreNotice = ref('');
    const regranting = ref(false);
    // ABR multi-file publish (≤8 variants), composed here so the
    // share button needs only one controller.
    const abr = useLocalAbr(socket, getRoomId);

    function send(type: string, fields: Record<string, unknown>): boolean {
        return socket.send({ type, roomId: getRoomId(), ...fields });
    }

    // Read the persisted handles for this room (no gesture needed for the
    // read itself). Records with a usable handle become re-grant candidates;
    // records whose handle is gone surface a missing-handle notice.
    async function refreshRestore(): Promise<void> {
        let records: PersistedHandleRecord[];
        try {
            records = await listPersistedHandles(getRoomId());
        } catch {
            return;
        }
        const missing = records.filter((record) => !record.handle).length;
        const candidates = records.filter(
            (record) => record.handle && !getSharedLocalFile(record.localMediaId),
        );
        restoreCandidates.value = candidates.map((record) => ({
            localMediaId: record.localMediaId,
            filename: record.filename,
        }));
        if (candidates.length > 0) {
            restoreNotice.value =
                `${candidates.length} local file(s) need access re-granted after reload ` +
                `before this browser can serve them again.`;
        } else if (missing > 0) {
            restoreNotice.value = `${missing} saved file handle(s) are missing; those files must be shared again.`;
        } else {
            restoreNotice.value = '';
        }
    }

    // User-gesture step: queryPermission first, requestPermission when not
    // granted yet, then re-read the File back into the provider registry so
    // local-media:read answers work again. Handles that fail stay listed
    // with a missing-handle notice.
    async function regrantAccess(): Promise<void> {
        if (regranting.value) {
            return;
        }
        regranting.value = true;
        try {
            let records: PersistedHandleRecord[];
            try {
                records = await listPersistedHandles(getRoomId());
            } catch {
                restoreNotice.value = 'Could not read the saved file handles.';
                return;
            }
            const byId = new Map(records.map((record) => [record.localMediaId, record]));
            const remaining: RestoreCandidate[] = [];
            let failed = 0;
            for (const candidate of restoreCandidates.value) {
                const record = byId.get(candidate.localMediaId);
                const handle: FsFileHandle | null = record?.handle ?? null;
                if (!handle) {
                    failed += 1;
                    continue;
                }
                const current = await queryHandlePermission(handle);
                let state = current;
                if (state !== 'granted') {
                    state = await requestHandlePermission(handle);
                }
                // Handles without a permission API (null) are already usable.
                if (state !== 'granted' && state !== null) {
                    remaining.push(candidate);
                    continue;
                }
                try {
                    registerSharedFile(candidate.localMediaId, await handle.getFile());
                } catch {
                    failed += 1;
                }
            }
            restoreCandidates.value = remaining;
            if (remaining.length > 0) {
                restoreNotice.value =
                    `${remaining.length} local file(s) still need access re-granted ` +
                    `before this browser can serve them again.`;
            } else if (failed > 0) {
                restoreNotice.value = `${failed} saved file handle(s) are missing; those files must be shared again.`;
            } else {
                restoreNotice.value = '';
            }
        } finally {
            regranting.value = false;
        }
    }

    // Answer one local-media:read: slice [start, end] inclusive from the
    // in-memory File and reply local-media:chunk. Binary G03 frame first,
    // JSON base64 fallback; range failures reply JSON {requestId, error}.
    async function answerRead(message: WireMessage): Promise<void> {
        const frame = unwrapPayload(message);
        if (frame.type !== 'local-media:read') {
            return;
        }
        // The server addresses a read to the media owner only; a frame for
        // another user is not ours to answer.
        const selfUid = getSelfUid();
        if (selfUid === null || frame.targetUserId !== selfUid) {
            return;
        }
        const requestId = typeof frame.requestId === 'string' ? frame.requestId : null;
        const localMediaId = typeof frame.localMediaId === 'string' ? frame.localMediaId : null;
        if (!requestId || !localMediaId) {
            return;
        }
        const fail = (error: string): void => {
            send('local-media:chunk', { requestId, error });
        };
        const file = getSharedLocalFile(localMediaId);
        if (!file) {
            fail('provider_unavailable');
            return;
        }
        const { start, end } = frame;
        if (
            typeof start !== 'number' ||
            typeof end !== 'number' ||
            !Number.isFinite(start) ||
            !Number.isFinite(end) ||
            start < 0 ||
            end < start ||
            start >= file.size
        ) {
            fail('invalid_range');
            return;
        }
        const clampedEnd = Math.min(Math.floor(end), file.size - 1);
        const clampedStart = Math.floor(start);
        let bytes: Uint8Array;
        try {
            bytes = new Uint8Array(await file.slice(clampedStart, clampedEnd + 1).arrayBuffer());
        } catch {
            fail('read_failed');
            return;
        }
        if (socket.sendBinary(encodeChunkFrame(requestId, bytes))) {
            return;
        }
        send('local-media:chunk', { requestId, localMediaId, data: bytesToBase64(bytes) });
    }

    const offRead = socket.on('local-media:read', (message) => {
        void answerRead(message);
    });

    function dispose(): void {
        offRead();
        abr.dispose();
    }

    onUnmounted(dispose);
    onMounted(() => {
        void refreshRestore();
    });

    // Full share flow: validate, hold the File, probe duration, queue the
    // file through the REST add:local route, then local-media:ready
    // {ready: true} so the server flips the item from resolving to ready
    // (G04).
    async function shareFile(picked: PickedLocalFile): Promise<LocalShareResult> {
        const { file, handle } = picked;
        const fail = (error: string): LocalShareResult => ({
            ok: false,
            localMediaId: null,
            error,
        });
        if (file.size <= 0) {
            return fail('File is empty.');
        }
        const mimeType = resolveShareableMimeType(file);
        if (!mimeType) {
            return fail('Only video or audio files can be shared.');
        }
        const localMediaId = crypto.randomUUID();
        registerSharedFile(localMediaId, file);
        if (handle) {
            void persistHandleBestEffort(handle, {
                localMediaId,
                roomId: getRoomId(),
                filename: file.name || 'Local media',
                mimeType,
                sizeBytes: file.size,
            });
        }
        const duration = await probeLocalDurationSeconds(file);
        try {
            await addPlaylistLocal(getRoomId(), {
                localMediaId,
                name: file.name || 'Local media',
                mimeType,
                sizeBytes: file.size,
                ...(duration !== null ? { durationSeconds: duration } : {}),
            });
        } catch (error) {
            forgetSharedFile(localMediaId);
            return fail(error instanceof ApiError ? error.message : 'Could not queue the file.');
        }
        send('local-media:ready', {
            localMediaId,
            ready: true,
            name: file.name || 'Local media',
            sizeBytes: file.size,
            contentType: mimeType,
        });
        lastSharedId.value = localMediaId;
        return { ok: true, localMediaId, error: null };
    }

    // Picker + share in one step for the button.
    async function pickAndShare(): Promise<LocalShareResult> {
        if (sharing.value) {
            return { ok: false, localMediaId: null, error: null };
        }
        sharing.value = true;
        shareError.value = '';
        try {
            const picked = await pickLocalMediaFile();
            if (!picked) {
                return { ok: false, localMediaId: null, error: null };
            }
            const result = await shareFile(picked);
            if (result.error) {
                shareError.value = result.error;
            }
            return result;
        } finally {
            sharing.value = false;
        }
    }

    return {
        sharing,
        shareError,
        lastSharedId,
        pickAndShare,
        shareFile,
        restoreCandidates,
        restoreNotice,
        regranting,
        refreshRestore,
        regrantAccess,
        abrSharing: abr.abrSharing,
        abrError: abr.abrError,
        pickAndShareAbr: abr.pickAndShareAbr,
        dispose,
    };
}

export type LocalShareController = ReturnType<typeof useLocalShare>;

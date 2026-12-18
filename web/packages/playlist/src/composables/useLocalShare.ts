// Local-file share provider (local share, local media): the provider
// browser holds the File in memory (no upload), probes duration with a
// hidden video element, queues it through the REST add:local route, answers the server's
// local-media:read range requests with local-media:chunk (binary frame
// first, JSON base64 fallback), then sends local-media:ready. The FSA handle
// persist and the reload-restore flow live in localMediaFiles plus
// localShareRestore; the read serving in localShareServe and the notice text
// in localShareNotices. The room page owns one instance and passes it to
// LocalShareButton; every inbound read is routed through the page's
// RoomSocket subscription here.

import { addPlaylistLocal } from '@bakawatch/api/http/playlist.ts';
import type { RoomSocket, WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { ApiError } from '@bakawatch/api/types.ts';
import { guardedAsync } from '@bakawatch/shared/utils/guard.ts';
import { onMounted, onUnmounted, ref, watch } from 'vue';

import {
    type PickedLocalFile,
    forgetSharedFile,
    getSharedLocalFile,
    persistHandleBestEffort,
    pickLocalMediaFile,
    probeLocalDurationSeconds,
    registerSharedFile,
    resolveShareableMimeType,
} from './localMediaFiles';
import { pendingAccessNotice, refreshAccessNotice } from './localShareNotices';
import {
    type RestoreCandidate,
    loadPersistedRecords,
    regrantCandidates,
} from './localShareRestore';
import {
    type ReadPlan,
    type ReadResolution,
    bytesToBase64,
    encodeChunkFrame,
    readFileBytes,
    resolveRead,
} from './localShareServe';

export type { PickedLocalFile } from './localMediaFiles';
export {
    canUseFilePicker,
    getSharedLocalFile,
    pickLocalMediaFile,
    probeLocalDurationSeconds,
    resolveShareableMimeType,
} from './localMediaFiles';

interface LocalShareResult {
    ok: boolean;
    localMediaId: string | null;
    error: string | null;
}

type SharePreparation = { mimeType: string; ok: true } | { error: string; ok: false };

function makeShareFailure(error: string): LocalShareResult {
    return { error, localMediaId: null, ok: false };
}

function prepareShare(file: File): SharePreparation {
    if (file.size <= 0) {
        return { error: 'File is empty.', ok: false };
    }
    const mimeType = resolveShareableMimeType(file);
    if (!mimeType) {
        return { error: 'Only video or audio files can be shared.', ok: false };
    }
    return { mimeType, ok: true };
}

export function useLocalShare(
    socket: RoomSocket,
    getRoomId: () => string,
    getSelfUid: () => string | null,
) {
    const sharing = ref(false);
    const shareError = ref('');
    // Reload-restore flow: persisted FSA handles from IndexedDB
    // need a fresh user gesture (requestPermission) before this tab can
    // answer range reads again.
    const restoreCandidates = ref<RestoreCandidate[]>([]);
    const restoreNotice = ref('');
    const regranting = ref(false);

    const ops = {
        announceReady: (localMediaId: string, mimeType: string, file: File): void => {
            ops.send('local-media:ready', {
                contentType: mimeType,
                localMediaId,
                name: file.name || 'Local media',
                ready: true,
                sizeBytes: file.size,
            });
        },

        answerRead: async (message: WireMessage): Promise<void> => {
            await ops.replyToRead(resolveRead(message, getSelfUid()));
        },

        dispose: (offRead: () => void): void => {
            offRead();
        },

        // Hold the File in the provider registry and persist the FSA handle
        // best effort so a reload can re-grant it.
        holdPickedFile: (picked: PickedLocalFile, localMediaId: string, mimeType: string): void => {
            registerSharedFile(localMediaId, picked.file);
            if (!picked.handle) {
                return;
            }
            void persistHandleBestEffort(picked.handle, {
                filename: picked.file.name || 'Local media',
                localMediaId,
                mimeType,
                roomId: getRoomId(),
                sizeBytes: picked.file.size,
            });
        },

        // Picker + share in one step for the button.
        pickAndShare: async (): Promise<LocalShareResult> => {
            if (sharing.value) {
                return { error: null, localMediaId: null, ok: false };
            }
            sharing.value = true;
            try {
                return await ops.sharePickedFile();
            } finally {
                sharing.value = false;
            }
        },

        // Queue the file through the REST add:local route; a non-null result
        // is the error message for the caller.
        queueLocalShare: async (
            localMediaId: string,
            mimeType: string,
            file: File,
        ): Promise<string | null> => {
            const duration = await probeLocalDurationSeconds(file);
            return guardedAsync<string | null>(
                async () => {
                    await addPlaylistLocal(getRoomId(), {
                        localMediaId,
                        mimeType,
                        name: file.name || 'Local media',
                        sizeBytes: file.size,
                        ...(duration !== null ? { durationSeconds: duration } : {}),
                    });
                    return null;
                },
                (error) => {
                    console.error(
                        `[bakawatch] local share: could not queue ${localMediaId}`,
                        error,
                    );
                    forgetSharedFile(localMediaId);
                    return error instanceof ApiError ? error.message : 'Could not queue the file.';
                },
            );
        },

        // Read the persisted handles for this room (no gesture needed for the
        // read itself). Records with a usable handle become re-grant candidates;
        // records whose handle is gone surface a missing-handle notice.
        refreshRestore: async (): Promise<void> => {
            const roomId = getRoomId();
            const records = await loadPersistedRecords(roomId);
            if (records === null || getRoomId() !== roomId) {
                return;
            }
            const missing = records.filter((record) => !record.handle).length;
            const candidates = records.filter(
                (record) => record.handle && !getSharedLocalFile(record.localMediaId),
            );
            restoreCandidates.value = candidates.map((record) => ({
                filename: record.filename,
                localMediaId: record.localMediaId,
            }));
            restoreNotice.value = refreshAccessNotice(candidates.length, missing);
        },

        // User-gesture step: queryPermission first, requestPermission when not
        // granted yet, then re-read the File back into the provider registry so
        // local-media:read answers work again. Handles that fail stay listed
        // with a missing-handle notice.
        regrantAccess: async (): Promise<void> => {
            if (regranting.value) {
                return;
            }
            regranting.value = true;
            try {
                await ops.regrantAll();
            } finally {
                regranting.value = false;
            }
        },

        regrantAll: async (): Promise<void> => {
            const roomId = getRoomId();
            const records = await loadPersistedRecords(roomId);
            if (getRoomId() !== roomId) {
                return;
            }
            if (records === null) {
                restoreNotice.value = 'Could not read the saved file handles.';
                return;
            }
            const byId = new Map(records.map((record) => [record.localMediaId, record]));
            const outcome = await regrantCandidates(restoreCandidates.value, byId);
            if (getRoomId() !== roomId) {
                return;
            }
            restoreCandidates.value = outcome.remaining;
            restoreNotice.value = pendingAccessNotice(outcome.remaining.length, outcome.failed);
        },

        replyToRead: async (resolution: ReadResolution): Promise<void> => {
            if (resolution.kind === 'ignore') {
                return;
            }
            if (resolution.kind === 'error') {
                ops.sendReadError(resolution.requestId, resolution.error);
            } else {
                await ops.serveChunk(resolution.plan);
            }
        },

        send: (type: string, fields: Record<string, unknown>): boolean =>
            socket.send({ roomId: getRoomId(), type, ...fields }),

        sendReadError: (requestId: string, error: string): void => {
            ops.send('local-media:chunk', { error, requestId });
        },

        // Slice [from, to] from the in-memory File and reply local-media:chunk.
        // Binary frame first, JSON base64 fallback.
        serveChunk: async (plan: ReadPlan): Promise<void> => {
            const bytes = await readFileBytes(plan.file, plan.from, plan.to);
            if (!bytes) {
                ops.sendReadError(plan.requestId, 'read_failed');
                return;
            }
            if (socket.sendBinary(encodeChunkFrame(plan.requestId, bytes))) {
                return;
            }
            ops.send('local-media:chunk', {
                data: bytesToBase64(bytes),
                localMediaId: plan.localMediaId,
                requestId: plan.requestId,
            });
        },

        // Full share flow: validate, hold the File, probe duration, queue the
        // file through the REST add:local route, then local-media:ready
        // {ready: true} so the server flips the item from resolving to ready.
        shareFile: async (picked: PickedLocalFile): Promise<LocalShareResult> => {
            const preparation = prepareShare(picked.file);
            if (!preparation.ok) {
                return makeShareFailure(preparation.error);
            }
            const localMediaId = crypto.randomUUID();
            ops.holdPickedFile(picked, localMediaId, preparation.mimeType);
            const queueError = await ops.queueLocalShare(
                localMediaId,
                preparation.mimeType,
                picked.file,
            );
            if (queueError !== null) {
                return makeShareFailure(queueError);
            }
            ops.announceReady(localMediaId, preparation.mimeType, picked.file);
            return { error: null, localMediaId, ok: true };
        },

        sharePickedFile: async (): Promise<LocalShareResult> => {
            shareError.value = '';
            const picked = await pickLocalMediaFile();
            if (!picked) {
                return { error: null, localMediaId: null, ok: false };
            }
            const result = await ops.shareFile(picked);
            if (result.error) {
                shareError.value = result.error;
            }
            return result;
        },
    };

    const offRead = socket.on('local-media:read', (message) => {
        void ops.answerRead(message);
    });

    onUnmounted(() => {
        ops.dispose(offRead);
    });
    onMounted(() => {
        void ops.refreshRestore();
    });
    // Restore candidates are per room: drop the list of the room being left
    // and read the one the page moved to.
    watch(getRoomId, () => {
        restoreCandidates.value = [];
        restoreNotice.value = '';
        void ops.refreshRestore();
    });

    return {
        dispose: () => ops.dispose(offRead),
        pickAndShare: ops.pickAndShare,
        regrantAccess: ops.regrantAccess,
        regranting,
        restoreCandidates,
        restoreNotice,
        shareError,
        sharing,
    };
}

export type LocalShareController = ReturnType<typeof useLocalShare>;

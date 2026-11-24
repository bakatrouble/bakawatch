// ABR publish from the provider browser (task S06): the owner
// picks up to 8 files of different heights in one dialog (first file is
// the parent). Each file is shared like a single file (HTTP add-local, then
// local-media:ready), then local-media:abr:publish ties the renditions
// to the parent ({parentLocalMediaId, durationSec,
// variants[1..8] {localMediaId, height, bandwidth, label, mimeType,
// sizeBytes, name}}). Heights come from the metadata probe, bandwidth
// from size and the parent duration, labels from height (720p). Transcode
// is out of scope: the user picks the variant files.
import { onUnmounted, ref } from 'vue';
import { addPlaylistLocal } from '../api/http/playlist';
import type { RoomSocket } from '../realtime/ws';
import {
    estimateBandwidth,
    forgetSharedFile,
    labelForHeight,
    persistHandleBestEffort,
    pickLocalMediaFiles,
    probeLocalMedia,
    registerSharedFile,
    resolveShareableMimeType,
} from './localMediaFiles';

export const ABR_MAX_FILES = 8;

export interface AbrShareResult {
    ok: boolean;
    parentLocalMediaId: string | null;
    error: string | null;
}

export function useLocalAbr(socket: RoomSocket, getRoomId: () => string) {
    const abrSharing = ref(false);
    const abrError = ref('');

    function send(type: string, fields: Record<string, unknown>): boolean {
        return socket.send({ type, roomId: getRoomId(), ...fields });
    }

    // Share one variant file: hold the File, persist the FSA handle, queue it
    // over HTTP (POST /api/rooms/{id}/playlist/items/local), then announce
    // local-media:ready on the socket. Returns its id or null when the queue
    // call fails.
    async function shareVariantFile(
        file: File,
        handle: { getFile: () => Promise<File> } | null,
        mimeType: string,
        durationSeconds: number | null,
    ): Promise<string | null> {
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
        try {
            await addPlaylistLocal(getRoomId(), {
                localMediaId,
                name: file.name || 'Local media',
                mimeType,
                sizeBytes: file.size,
                ...(durationSeconds !== null ? { durationSeconds } : {}),
            });
        } catch {
            forgetSharedFile(localMediaId);
            return null;
        }
        send('local-media:ready', {
            localMediaId,
            ready: true,
            name: file.name || 'Local media',
            sizeBytes: file.size,
            contentType: mimeType,
        });
        return localMediaId;
    }

    // Multi-file share + local-media:abr:publish for the parent (files[0]).
    // Every picked file becomes a variant (parent included, so the parent
    // bytes stay listed in the HLS master the server builds from variants).
    async function pickAndShareAbr(): Promise<AbrShareResult> {
        if (abrSharing.value) {
            return { ok: false, parentLocalMediaId: null, error: null };
        }
        abrSharing.value = true;
        abrError.value = '';
        try {
            const picked = await pickLocalMediaFiles(ABR_MAX_FILES);
            if (!picked) {
                return { ok: false, parentLocalMediaId: null, error: null };
            }
            const fail = (error: string): AbrShareResult => {
                abrError.value = error;
                return { ok: false, parentLocalMediaId: null, error };
            };
            const mimeTypes: string[] = [];
            for (const entry of picked) {
                if (entry.file.size <= 0) {
                    return fail(`"${entry.file.name || 'Local media'}" is empty.`);
                }
                const mimeType = resolveShareableMimeType(entry.file);
                if (!mimeType) {
                    return fail(`"${entry.file.name || 'Local media'}" is not video or audio.`);
                }
                mimeTypes.push(mimeType);
            }
            const probed = await Promise.all(picked.map((entry) => probeLocalMedia(entry.file)));
            const parentDuration = probed[0]?.durationSeconds ?? null;
            if (parentDuration === null) {
                return fail('Could not read the parent file duration.');
            }
            const heights: number[] = [];
            for (let index = 0; index < probed.length; index += 1) {
                const height = probed[index]?.height ?? null;
                if (height === null || height <= 0) {
                    return fail(
                        `"${picked[index]?.file.name || 'Local media'}" has no detectable video height.`,
                    );
                }
                heights.push(Math.round(height));
            }
            if (new Set(heights).size !== heights.length) {
                return fail('ABR files must have different heights (one file per rendition).');
            }
            const ids: string[] = [];
            for (let index = 0; index < picked.length; index += 1) {
                const entry = picked[index];
                if (!entry) {
                    continue;
                }
                const id = await shareVariantFile(
                    entry.file,
                    entry.handle,
                    mimeTypes[index] ?? 'video/mp4',
                    probed[index]?.durationSeconds ?? null,
                );
                if (!id) {
                    for (const shared of ids) {
                        forgetSharedFile(shared);
                    }
                    return fail('Could not add the file to the playlist.');
                }
                ids.push(id);
            }
            const parentLocalMediaId = ids[0];
            if (!parentLocalMediaId) {
                return fail('Not connected.');
            }
            const variants = ids.map((localMediaId, index) => ({
                localMediaId,
                height: heights[index] ?? 0,
                bandwidth: estimateBandwidth(picked[index]?.file.size ?? 0, parentDuration),
                label: labelForHeight(heights[index] ?? 0),
                mimeType: mimeTypes[index] ?? 'video/mp4',
                sizeBytes: picked[index]?.file.size ?? 0,
                name: picked[index]?.file.name || 'Local media',
            }));
            send('local-media:abr:publish', {
                parentLocalMediaId,
                durationSec: parentDuration,
                variants,
            });
            return { ok: true, parentLocalMediaId, error: null };
        } finally {
            abrSharing.value = false;
        }
    }

    function dispose(): void {
        // No subscriptions; kept symmetric with the other controllers.
    }

    onUnmounted(dispose);

    return { abrSharing, abrError, pickAndShareAbr, dispose };
}

export type LocalAbrController = ReturnType<typeof useLocalAbr>;

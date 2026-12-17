// Reload-restore of the local-file share: the room's persisted FSA handles
// are read back from IndexedDB. A handle that still has access is linked
// again into the provider registry; one that needs a user gesture stays a
// candidate; one that cannot be reused is counted as missing.

import { guardedAsync } from '@bakawatch/shared/utils/guard.ts';

import {
    type FsFileHandle,
    type PersistedHandleRecord,
    listPersistedHandles,
    queryHandlePermission,
    registerSharedFile,
    requestHandlePermission,
} from './localMediaFiles';

export interface RestoreCandidate {
    localMediaId: string;
    filename: string;
}

export interface RegrantOutcome {
    failed: number;
    remaining: RestoreCandidate[];
}

// 'kept' means the handle still needs a gesture, 'missing' means it cannot be
// reused, 'linked' means the File is registered.
type RegrantResult = 'kept' | 'linked' | 'missing';

// Null when the handles could not be read; the caller shows that state.
export async function loadPersistedRecords(
    roomId: string,
): Promise<PersistedHandleRecord[] | null> {
    return guardedAsync(
        () => listPersistedHandles(roomId),
        (error) => {
            console.error(
                `[bakawatch] local share: could not read the saved handles of ${roomId}`,
                error,
            );
            return null;
        },
    );
}

async function handleAccessState(handle: FsFileHandle): Promise<PermissionState | null> {
    const current = await queryHandlePermission(handle);
    if (current === 'granted') {
        return current;
    }
    return requestHandlePermission(handle);
}

async function linkCandidateFile(
    candidate: RestoreCandidate,
    handle: FsFileHandle,
): Promise<boolean> {
    return guardedAsync(
        async () => {
            registerSharedFile(candidate.localMediaId, await handle.getFile());
            return true;
        },
        (error) => {
            console.error(
                `[bakawatch] local share: could not re-open the saved file ${candidate.localMediaId}`,
                error,
            );
            return false;
        },
    );
}

async function regrantCandidate(
    candidate: RestoreCandidate,
    byId: Map<string, PersistedHandleRecord>,
): Promise<RegrantResult> {
    const record = byId.get(candidate.localMediaId);
    const handle: FsFileHandle | null = record?.handle ?? null;
    if (!handle) {
        return 'missing';
    }
    const state = await handleAccessState(handle);
    // Handles without a permission API (null) are already usable.
    if (state !== 'granted' && state !== null) {
        return 'kept';
    }
    if (!(await linkCandidateFile(candidate, handle))) {
        return 'missing';
    }
    return 'linked';
}

export async function regrantCandidates(
    candidates: RestoreCandidate[],
    byId: Map<string, PersistedHandleRecord>,
): Promise<RegrantOutcome> {
    const remaining: RestoreCandidate[] = [];
    let failed = 0;
    for (const candidate of candidates) {
        // oxlint-disable-next-line no-await-in-loop
        const result = await regrantCandidate(candidate, byId);
        if (result === 'kept') {
            remaining.push(candidate);
        } else if (result === 'missing') {
            failed += 1;
        }
    }
    return { failed, remaining };
}

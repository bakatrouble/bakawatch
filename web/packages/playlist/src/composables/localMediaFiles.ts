import { guardedAsync } from '@bakawatch/shared/utils/guard.ts';
// Shared local-media file helpers (task local-media): the in-memory
// provider registry, the shareable-mime gate, the metadata probe (duration
// + height), the FSA picker (single + multi) with an <input> fallback, the
// best-effort FSA handle persist to IndexedDB, and the permission helpers
// for the reload-restore flow. No socket code: useLocalShare builds its
// sends on top of this module.
export interface FsFileHandle {
    getFile: () => Promise<File>;
    queryPermission?: (opts?: { mode?: string }) => Promise<PermissionState>;
    requestPermission?: (opts?: { mode?: string }) => Promise<PermissionState>;
}

interface PickerWindow {
    showOpenFilePicker?: (options?: Record<string, unknown>) => Promise<FsFileHandle[]>;
}

function pickerOf(window_: Window): PickerWindow {
    return window_ as unknown as PickerWindow;
}

export function canUseFilePicker(): boolean {
    return typeof pickerOf(window).showOpenFilePicker === 'function';
}

// In-memory provider registry: tab-local File handles, no upload.
const sharedFiles = new Map<string, File>();

export function getSharedLocalFile(localMediaId: string): File | null {
    return sharedFiles.get(localMediaId) ?? null;
}

export function registerSharedFile(localMediaId: string, file: File): void {
    sharedFiles.set(localMediaId, file);
}

export function forgetSharedFile(localMediaId: string): void {
    sharedFiles.delete(localMediaId);
}

export interface PersistedHandleRecord {
    localMediaId: string;
    roomId: string;
    filename: string;
    mimeType: string;
    sizeBytes: number;
    handle: FsFileHandle | null;
}

const IDB_NAME = 'bakawatch-local-media';
// v2 adds the roomId index; the v1 store and its records carry over unchanged.
const IDB_VERSION = 2;
const IDB_STORE = 'handles';
const IDB_ROOM_INDEX = 'roomId';

function openHandlesDb(): Promise<IDBDatabase> {
    return new Promise((resolve, reject) => {
        const open = indexedDB.open(IDB_NAME, IDB_VERSION);
        open.addEventListener('upgradeneeded', () => {
            const tx = open.transaction;
            if (tx === null) {
                console.error('localMediaFiles: handle store upgrade ran without a transaction');
                return;
            }
            const store = tx.db.objectStoreNames.contains(IDB_STORE)
                ? tx.objectStore(IDB_STORE)
                : tx.db.createObjectStore(IDB_STORE, { keyPath: 'localMediaId' });
            if (!store.indexNames.contains(IDB_ROOM_INDEX)) {
                store.createIndex(IDB_ROOM_INDEX, 'roomId');
            }
        });
        open.addEventListener('blocked', () => {
            console.warn('localMediaFiles: handle store upgrade is blocked by another tab');
        });
        open.addEventListener('success', () => resolve(open.result));
        open.addEventListener('error', () => reject(open.error ?? new Error('idb open failed')));
    });
}

// Best-effort FSA handle persist: never blocks sharing when unavailable.
export async function persistHandleBestEffort(
    handle: FsFileHandle,
    record: Omit<PersistedHandleRecord, 'handle'>,
): Promise<void> {
    await guardedAsync(
        async () => {
            const db = await openHandlesDb();
            try {
                await new Promise<void>((resolve, reject) => {
                    const tx = db.transaction(IDB_STORE, 'readwrite');
                    tx.addEventListener('complete', () => resolve());
                    tx.addEventListener('error', () =>
                        reject(tx.error ?? new Error('idb write failed')),
                    );
                    tx.objectStore(IDB_STORE).put({ ...record, handle });
                });
            } finally {
                db.close();
            }
        },
        (error) => {
            // Persistence is a bonus; the in-memory File still serves viewers.
            console.error('localMediaFiles: could not persist the file handle', error);
        },
    );
}

// The persisted handle records of one room (reload-restore flow), read
// through the roomId index. Records whose handle is missing (earlier writes,
// evicted blobs) come back with a null handle so the caller can show a notice
// instead of failing.
export async function listPersistedHandles(roomId: string): Promise<PersistedHandleRecord[]> {
    const db = await openHandlesDb();
    try {
        const rows: unknown = await readRoomRows(db, roomId);
        if (!Array.isArray(rows)) {
            return [];
        }
        return recordsOf(rows, roomId);
    } finally {
        db.close();
    }
}

function readRoomRows(db: IDBDatabase, roomId: string): Promise<unknown> {
    return new Promise((resolve, reject) => {
        const tx = db.transaction(IDB_STORE, 'readonly');
        const request = tx.objectStore(IDB_STORE).index(IDB_ROOM_INDEX).getAll(roomId);
        request.addEventListener('success', () => resolve(request.result));
        request.addEventListener('error', () =>
            reject(request.error ?? new Error('idb read failed')),
        );
    });
}

// Shape-checks the rows the index returned; the roomId test stays as a guard.
function recordsOf(rows: unknown[], roomId: string): PersistedHandleRecord[] {
    const records: PersistedHandleRecord[] = [];
    for (const row of rows) {
        const record = persistedRecordOf(row, roomId);
        if (record !== null) {
            records.push(record);
        }
    }
    return records;
}

function persistedRecordOf(row: unknown, roomId: string): PersistedHandleRecord | null {
    if (typeof row !== 'object' || row === null) {
        return null;
    }
    const record = row as Record<string, unknown>;
    if (record.roomId !== roomId || typeof record.localMediaId !== 'string') {
        return null;
    }
    const handle =
        record.handle !== null && typeof record.handle === 'object'
            ? (record.handle as FsFileHandle)
            : null;
    return {
        filename: typeof record.filename === 'string' ? record.filename : 'Local media',
        handle,
        localMediaId: record.localMediaId,
        mimeType: typeof record.mimeType === 'string' ? record.mimeType : '',
        roomId,
        sizeBytes: typeof record.sizeBytes === 'number' ? record.sizeBytes : 0,
    };
}

// Read permission state without a user gesture; null when the handle has
// no permission API (plain fallback or a browser without the permission API).
export async function queryHandlePermission(handle: FsFileHandle): Promise<PermissionState | null> {
    return guardedAsync(
        async () => (handle.queryPermission ? handle.queryPermission({ mode: 'read' }) : null),
        (error) => {
            console.error('localMediaFiles: queryPermission failed', error);
            return null;
        },
    );
}

// Request read permission: must run on a user gesture. Null when the
// handle has no permission API (treated as already usable).
export async function requestHandlePermission(
    handle: FsFileHandle,
): Promise<PermissionState | null> {
    return guardedAsync(
        async () => (handle.requestPermission ? handle.requestPermission({ mode: 'read' }) : null),
        (error) => {
            console.error('localMediaFiles: requestPermission failed', error);
            return null;
        },
    );
}

const EXTENSION_MIME: Record<string, string> = {
    aac: 'audio/aac',
    flac: 'audio/flac',
    m4a: 'audio/mp4',
    m4v: 'video/mp4',
    mkv: 'video/x-matroska',
    mov: 'video/quicktime',
    mp3: 'audio/mpeg',
    mp4: 'video/mp4',
    oga: 'audio/ogg',
    ogg: 'audio/ogg',
    ogv: 'video/ogg',
    opus: 'audio/opus',
    wav: 'audio/wav',
    webm: 'video/webm',
};

// MIME-type gate: File.type first, then the extension. Null means
// "not a playable local file".
export function resolveShareableMimeType(file: File): string | null {
    const declared = file.type.trim().toLowerCase();
    if (declared.startsWith('video/') || declared.startsWith('audio/')) {
        return file.type.trim();
    }
    const dot = file.name.lastIndexOf('.');
    const ext = dot !== -1 ? file.name.slice(dot + 1).toLowerCase() : '';
    return EXTENSION_MIME[ext] ?? null;
}

interface ProbedMedia {
    durationSeconds: number | null;
    height: number | null;
}

// Metadata probe: hidden video element, metadata
// only. Height is null for audio files (videoHeight 0) or probe failures.
function probeLocalMedia(file: File): Promise<ProbedMedia> {
    return new Promise((resolve) => {
        const url = URL.createObjectURL(file);
        const video = document.createElement('video');
        video.preload = 'metadata';
        video.muted = true;
        let settled = false;
        const done = (value: ProbedMedia): void => {
            if (settled) {
                return;
            }
            settled = true;
            window.clearTimeout(timer);
            URL.revokeObjectURL(url);
            resolve(value);
        };
        const timer = window.setTimeout(
            () => done({ durationSeconds: null, height: null }),
            15_000,
        );
        video.addEventListener('loadedmetadata', () => {
            const { duration } = video;
            done({
                durationSeconds: Number.isFinite(duration) && duration > 0 ? duration : null,
                height:
                    Number.isFinite(video.videoHeight) && video.videoHeight > 0
                        ? video.videoHeight
                        : null,
            });
        });
        video.addEventListener('error', () => {
            console.error('localMediaFiles: metadata probe failed', video.error);
            done({ durationSeconds: null, height: null });
        });
        video.src = url;
    });
}

// Duration probe kept for the single-file share path.
export async function probeLocalDurationSeconds(file: File): Promise<number | null> {
    return (await probeLocalMedia(file)).durationSeconds;
}

export interface PickedLocalFile {
    file: File;
    handle: FsFileHandle | null;
}

// The page-mounted LocalFilePicker registers its open function here. The
// composables reach the input through it, so no <input> is created ad hoc.
type FileInputOpen = (accept: string, multiple: boolean) => Promise<File[]>;

let openFileInput: FileInputOpen | null = null;

export function registerFileInput(open: FileInputOpen): () => void {
    openFileInput = open;
    return () => {
        if (openFileInput === open) {
            openFileInput = null;
        }
    };
}

function pickViaInput(accept: string, multiple: boolean): Promise<File[]> {
    if (openFileInput === null) {
        return Promise.resolve([]);
    }
    return openFileInput(accept, multiple);
}

const PICKER_ACCEPT = [{ accept: { 'audio/*': [], 'video/*': [] }, description: 'Video or audio' }];

// FSA picker when available, plain <input type=file> fallback. Returns
// null when the user cancels; otherwise up to maxCount picked files.
async function pickLocalMediaFiles(maxCount: number): Promise<PickedLocalFile[] | null> {
    const pick = pickerOf(window).showOpenFilePicker;
    if (pick) {
        return pickWithFilePicker(pick, maxCount);
    }
    const files = await pickViaInput('video/*,audio/*', true);
    if (files.length === 0) {
        return null;
    }
    return files.slice(0, Math.max(1, maxCount)).map((file) => ({ file, handle: null }));
}

async function pickWithFilePicker(
    pick: (options?: Record<string, unknown>) => Promise<FsFileHandle[]>,
    maxCount: number,
): Promise<PickedLocalFile[] | null> {
    return guardedAsync<PickedLocalFile[] | null>(
        async () => {
            const handles = await pick.call(window, {
                multiple: true,
                types: PICKER_ACCEPT,
            });
            if (!handles || handles.length === 0) {
                return null;
            }
            // Read the files concurrently; Promise.all keeps the picker order.
            const picked: PickedLocalFile[] = await Promise.all(
                handles.slice(0, Math.max(1, maxCount)).map(async (handle) => ({
                    file: await handle.getFile(),
                    handle,
                })),
            );
            return picked.length > 0 ? picked : null;
        },
        (error) => {
            // Cancelling the picker rejects with AbortError: not a failure.
            const log =
                error instanceof DOMException && error.name === 'AbortError'
                    ? console.info
                    : console.error;
            log('localMediaFiles: file picker did not return files', error);
            return null;
        },
    );
}

// Single-file pick for the classic share path.
export async function pickLocalMediaFile(): Promise<PickedLocalFile | null> {
    const files = await pickLocalMediaFiles(1);
    return files?.[0] ?? null;
}

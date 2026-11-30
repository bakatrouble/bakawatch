// Local-source 403 recovery: a range request that answers 403
// means the viewer capability expired or was rotated. Probe the resolved
// local source where it is set; on a 403 send viewer:remint once per source
// load, then let the rotated session:capabilities rebuild the URL for the
// retry. The app never loops: one remint per source path.

import type { RoomSocket } from '@bakawatch/api/realtime/ws.ts';
import { watch } from 'vue';

type SourceRetryAction = 'remint-and-retry' | 'give-up';

// Pure decision: only a 403 with no retry used yet remints and retries.
function decideSourceRetry(status: number | null, retriesUsed: number): SourceRetryAction {
    if (status === 403 && retriesUsed < 1) {
        return 'remint-and-retry';
    }
    return 'give-up';
}

// Retry accounting keys on the path, not the query: the remint rotation
// changes ?vt= but the path stays the same, so the retried load is still
// recognised as the one retry.
function sourceKey(src: string): string {
    const query = src.indexOf('?');
    return query !== -1 ? src.slice(0, query) : src;
}

function shouldRemint(status: number, retried: boolean): boolean {
    return decideSourceRetry(status, retried ? 1 : 0) === 'remint-and-retry';
}

// Bounded: a long session must not grow this without limit.
function trimReminted(reminted: Set<string>): void {
    if (reminted.size <= 50) {
        return;
    }
    const [oldest] = reminted;
    if (oldest !== undefined) {
        reminted.delete(oldest);
    }
}

// The response status of the range probe, null when the request failed.
async function fetchSourceStatus(fetchImpl: typeof fetch, src: string): Promise<number | null> {
    try {
        const response = await fetchImpl(src, { headers: { Range: 'bytes=0-0' } });
        const { status } = response;
        await response.arrayBuffer();
        return status;
    } catch {
        return null;
    }
}

export function useLocalSourceRetry(
    socket: RoomSocket,
    getRoomId: () => string,
    getSrc: () => string,
    fetchImpl: typeof fetch = fetch,
): { probe: (src: string) => Promise<void> } {
    const reminted = new Set<string>();

    async function probe(src: string): Promise<void> {
        if (!src.startsWith('/api/media/local/')) {
            return;
        }
        const key = sourceKey(src);
        const status = await fetchSourceStatus(fetchImpl, src);
        if (status === null || !shouldRemint(status, reminted.has(key))) {
            return;
        }
        reminted.add(key);
        trimReminted(reminted);
        socket.send({ roomId: getRoomId(), type: 'viewer:remint' });
    }

    watch(getSrc, (src) => {
        if (src !== '') {
            void probe(src);
        }
    });

    return { probe };
}

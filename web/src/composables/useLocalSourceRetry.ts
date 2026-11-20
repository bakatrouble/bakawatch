// Local-source 403 recovery (SYNC-120): a range request that answers 403
// means the viewer capability expired or was rotated. Probe the resolved
// local source where it is set; on a 403 send viewer:remint once per source
// load, then let the rotated session:capabilities rebuild the URL for the
// retry. The app never loops: one remint per source path.
import { watch } from 'vue';
import type { RoomSocket } from '../realtime/ws';

export type SourceRetryAction = 'remint-and-retry' | 'give-up';

// Pure decision: only a 403 with no retry used yet remints and retries.
export function decideSourceRetry(status: number | null, retriesUsed: number): SourceRetryAction {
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
    return query >= 0 ? src.slice(0, query) : src;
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
        let status: number | null = null;
        try {
            const response = await fetchImpl(src, { headers: { Range: 'bytes=0-0' } });
            status = response.status;
            await response.arrayBuffer();
        } catch {
            return;
        }
        if (decideSourceRetry(status, reminted.has(key) ? 1 : 0) === 'remint-and-retry') {
            reminted.add(key);
            // Bounded: a long session must not grow this without limit.
            if (reminted.size > 50) {
                const [oldest] = reminted;
                if (oldest !== undefined) {
                    reminted.delete(oldest);
                }
            }
            socket.send({ type: 'viewer:remint', roomId: getRoomId() });
        }
    }

    watch(getSrc, (src) => {
        if (src !== '') {
            void probe(src);
        }
    });

    return { probe };
}

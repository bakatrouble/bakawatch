import type { RoomSocket } from '@bakawatch/api/realtime/ws.ts';
import { describe, expect, it, vi } from 'vitest';

import { useLocalSourceRetry } from '../../src/composables/useLocalSourceRetry';

function socketStub(sent: unknown[]): RoomSocket {
    return {
        send: (message: Record<string, unknown> & { type: string }): boolean => {
            sent.push(message);
            return true;
        },
    } as unknown as RoomSocket;
}

function fetchStatus(status: number): typeof fetch {
    return (async () => new Response('', { status })) as typeof fetch;
}

describe('useLocalSourceRetry', () => {
    it('sends viewer:remint at most once per source load', async () => {
        const sent: unknown[] = [];
        const { probe } = useLocalSourceRetry(
            socketStub(sent),
            () => 'room-1',
            () => '',
            fetchStatus(403),
        );
        // First load 403s: remint. The rotated URL 403s again: no second remint.
        await probe('/api/media/local/abc?vt=old&uid=u');
        await probe('/api/media/local/abc?vt=new&uid=u');
        expect(sent).toHaveLength(1);
        expect(sent[0]).toMatchObject({ roomId: 'room-1', type: 'viewer:remint' });
    });

    it('remints once for each source path, not once per room', async () => {
        const sent: unknown[] = [];
        const { probe } = useLocalSourceRetry(
            socketStub(sent),
            () => 'room-1',
            () => '',
            fetchStatus(403),
        );
        await probe('/api/media/local/first?vt=a');
        await probe('/api/media/local/second?vt=b');
        expect(sent).toHaveLength(2);
    });

    it('does not remint for any status other than 403', async () => {
        for (const status of [200, 206, 400, 401, 404, 410, 429, 500]) {
            const sent: unknown[] = [];
            const { probe } = useLocalSourceRetry(
                socketStub(sent),
                () => 'room-1',
                () => '',
                fetchStatus(status),
            );
            await probe(`/api/media/local/status-${status}`);
            expect(sent, `status ${status}`).toHaveLength(0);
        }
    });

    it('does not remint when the probe never gets an answer', async () => {
        const sent: unknown[] = [];
        const failing = (async () => {
            throw new TypeError('network down');
        }) as typeof fetch;
        const { probe } = useLocalSourceRetry(
            socketStub(sent),
            () => 'room-1',
            () => '',
            failing,
        );
        await expect(probe('/api/media/local/offline')).resolves.toBeUndefined();
        expect(sent).toHaveLength(0);
    });

    it('ignores non-local sources', async () => {
        const fetchImpl = vi.fn(fetchStatus(403));
        const sent: unknown[] = [];
        const { probe } = useLocalSourceRetry(
            socketStub(sent),
            () => 'room-1',
            () => '',
            fetchImpl,
        );
        await probe('https://cdn.example/v.mp4');
        expect(fetchImpl).not.toHaveBeenCalled();
        expect(sent).toHaveLength(0);
    });
});

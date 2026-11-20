import { describe, expect, it, vi } from 'vitest';
import type { RoomSocket } from '../realtime/ws';
import { decideSourceRetry, useLocalSourceRetry } from './useLocalSourceRetry';

describe('decideSourceRetry', () => {
    it('remints and retries once on the first 403', () => {
        expect(decideSourceRetry(403, 0)).toBe('remint-and-retry');
    });

    it('gives up once the single retry is used', () => {
        expect(decideSourceRetry(403, 1)).toBe('give-up');
        expect(decideSourceRetry(403, 2)).toBe('give-up');
    });

    it('gives up on non-403 statuses', () => {
        for (const status of [200, 206, 400, 401, 404, 410, 429, 500]) {
            expect(decideSourceRetry(status, 0)).toBe('give-up');
        }
    });

    it('gives up when the probe never answered', () => {
        expect(decideSourceRetry(null, 0)).toBe('give-up');
    });
});

describe('useLocalSourceRetry', () => {
    function socketStub(sent: unknown[]): RoomSocket {
        return {
            send: (message: Record<string, unknown> & { type: string }): boolean => {
                sent.push(message);
                return true;
            },
        } as unknown as RoomSocket;
    }

    function fetch403(): typeof fetch {
        return (async () => new Response('', { status: 403 })) as typeof fetch;
    }

    it('sends viewer:remint at most once per source load', async () => {
        const sent: unknown[] = [];
        const { probe } = useLocalSourceRetry(
            socketStub(sent),
            () => 'room-1',
            () => '',
            fetch403(),
        );
        // First load 403s: remint. The rotated URL 403s again: no second remint.
        await probe('/api/media/local/abc?vt=old&uid=u');
        await probe('/api/media/local/abc?vt=new&uid=u');
        expect(sent).toHaveLength(1);
        expect(sent[0]).toMatchObject({ type: 'viewer:remint', roomId: 'room-1' });
    });

    it('ignores non-local sources', async () => {
        const fetchImpl = vi.fn(fetch403());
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

import { describe, expect, it, vi } from 'vitest';

import { serialized } from '../src/sync-queue';

async function settle(): Promise<void> {
    await new Promise((resolve) => setTimeout(resolve, 0));
}

describe('serialized', () => {
    it('never runs two passes at once, even when they start in the same tick', async () => {
        let running = 0;
        let peak = 0;
        const run = vi.fn(async () => {
            running += 1;
            peak = Math.max(peak, running);
            await settle();
            running -= 1;
        });
        const queued = serialized(run, () => {});
        void queued();
        await queued();
        expect(run).toHaveBeenCalledTimes(2);
        expect(peak).toBe(1);
    });

    it('keeps the order of the passes', async () => {
        const order: number[] = [];
        let next = 0;
        const run = async () => {
            next += 1;
            const id = next;
            await settle();
            order.push(id);
        };
        const queued = serialized(run, () => {});
        void queued();
        await queued();
        expect(order).toEqual([1, 2]);
    });

    it('reports a failed pass and still runs the passes after it', async () => {
        const failure = new Error('engine gone');
        const onError = vi.fn();
        let calls = 0;
        const run = async () => {
            calls += 1;
            if (calls === 1) {
                throw failure;
            }
        };
        const queued = serialized(run, onError);
        void queued();
        await queued();
        expect(onError).toHaveBeenCalledTimes(1);
        expect(onError).toHaveBeenCalledWith(failure);
        expect(calls).toBe(2);
    });
});

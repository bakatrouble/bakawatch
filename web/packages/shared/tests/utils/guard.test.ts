// guarded: a throwing call logs under its label and yields the fallback. guardedAsync: the same for a
// rejected promise, with the handler's value as the result.
import { afterEach, describe, expect, it, vi } from 'vitest';

import { guarded, guardedAsync } from '../../src/utils/guard';

afterEach(() => {
    vi.restoreAllMocks();
});

describe('guarded', () => {
    it('returns the call result when it does not throw', () => {
        expect(guarded('x:', () => 3, 0)).toBe(3);
    });

    it('logs under the label and returns the fallback when it throws', () => {
        const log = vi.spyOn(console, 'error').mockImplementation(() => {});
        const boom = new Error('mid-rebuild');
        expect(
            guarded(
                'player.x:',
                () => {
                    throw boom;
                },
                -1,
            ),
        ).toBe(-1);
        expect(log).toHaveBeenCalledWith('player.x:', boom);
    });
});

describe('guardedAsync', () => {
    it('resolves to the value when the promise resolves', async () => {
        await expect(
            guardedAsync(
                async () => 'ok',
                () => 'failed',
            ),
        ).resolves.toBe('ok');
    });

    it('resolves to the handler value with the error when the promise rejects', async () => {
        const failure = new Error('refused');
        const onError = vi.fn(() => false);
        await expect(
            guardedAsync(async () => {
                throw failure;
            }, onError),
        ).resolves.toBe(false);
        expect(onError).toHaveBeenCalledWith(failure);
    });
});

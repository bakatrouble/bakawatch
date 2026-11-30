import { describe, expect, it, vi } from 'vitest';

import type { Session } from '../../src/composables/useSession';
import { useSessionLoad } from '../../src/composables/useSessionLoad';

const loggedOut = { status: 'anonymous', userId: null } as unknown as Session;

describe('useSessionLoad', () => {
    it('returns the session and clears the failure on success', async () => {
        const fetchMe = vi.fn(async () => loggedOut);
        const { failed, load } = useSessionLoad(fetchMe);

        await expect(load()).resolves.toBe(loggedOut);
        expect(failed.value).toBe(false);
    });

    it('resolves null and flags the failure when the session load rejects', async () => {
        const fetchMe = vi.fn(async (): Promise<Session> => {
            throw new Error('HTTP 500');
        });
        const { failed, load } = useSessionLoad(fetchMe);

        await expect(load()).resolves.toBeNull();
        expect(failed.value).toBe(true);
    });

    it('a retry after a failure clears the flag when it succeeds', async () => {
        const fetchMe = vi
            .fn<() => Promise<Session>>()
            .mockRejectedValueOnce(new Error('HTTP 500'))
            .mockResolvedValueOnce(loggedOut);
        const { failed, load } = useSessionLoad(fetchMe);

        await load();
        expect(failed.value).toBe(true);
        await expect(load()).resolves.toBe(loggedOut);
        expect(failed.value).toBe(false);
    });
});

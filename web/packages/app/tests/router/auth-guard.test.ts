import type { Session } from '@bakawatch/core/composables/useSession.ts';
import { describe, expect, it, vi } from 'vitest';
import { ref } from 'vue';
import type { RouteLocationNormalizedLoaded } from 'vue-router';
import { authorizeRoute } from '../../src/router/auth-guard';

function route(
    fullPath: string,
    meta: Record<string, unknown> = {},
): RouteLocationNormalizedLoaded {
    return { fullPath, meta } as unknown as RouteLocationNormalizedLoaded;
}

function session(fields: Partial<Session>): Session {
    return { status: 'anonymous', userId: null, role: null, ...fields } as Session;
}

const loggedIn = session({ status: 'logged-in', userId: 'u1', role: 'user' });
const admin = session({ status: 'logged-in', userId: 'a1', role: 'admin' });

describe('authorizeRoute', () => {
    it('lets public routes through without loading the session', async () => {
        const fetchMe = vi.fn(async () => loggedIn);
        const openLogin = vi.fn();
        const result = await authorizeRoute(
            route('/room/x'),
            { session: ref(session({})), fetchMe },
            openLogin,
        );
        expect(result).toBe(true);
        expect(fetchMe).not.toHaveBeenCalled();
        expect(openLogin).not.toHaveBeenCalled();
    });

    it('goes home and opens login for the page asked for, when the session load fails', async () => {
        const openLogin = vi.fn();
        const result = await authorizeRoute(
            route('/account', { requiresAuth: true }),
            {
                session: ref(session({})),
                fetchMe: async () => {
                    throw new Error('HTTP 500');
                },
            },
            openLogin,
        );
        expect(result).toEqual({ path: '/' });
        expect(openLogin).toHaveBeenCalledWith('/account');
    });

    it('lets a logged-in session through', async () => {
        const current = ref(session({}));
        const openLogin = vi.fn();
        const result = await authorizeRoute(
            route('/account', { requiresAuth: true }),
            {
                session: current,
                // The real fetchMe stores the answer in the session ref.
                fetchMe: async () => {
                    current.value = loggedIn;
                    return loggedIn;
                },
            },
            openLogin,
        );
        expect(result).toBe(true);
        expect(openLogin).not.toHaveBeenCalled();
    });

    it('sends a logged-in non-admin home without opening login', async () => {
        const openLogin = vi.fn();
        const result = await authorizeRoute(
            route('/admin', { requiresAuth: true, requiresAdmin: true }),
            { session: ref(loggedIn), fetchMe: async () => loggedIn },
            openLogin,
        );
        expect(result).toEqual({ path: '/' });
        expect(openLogin).not.toHaveBeenCalled();
    });

    it('lets an admin into admin routes', async () => {
        const result = await authorizeRoute(
            route('/admin', { requiresAuth: true, requiresAdmin: true }),
            { session: ref(admin), fetchMe: async () => admin },
            vi.fn(),
        );
        expect(result).toBe(true);
    });
});

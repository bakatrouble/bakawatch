import { ApiError } from '@bakawatch/api/types.ts';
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
    return { role: null, status: 'anonymous', userId: null, ...fields } as Session;
}

const loggedIn = session({ role: 'user', status: 'logged-in', userId: 'u1' });
const admin = session({ role: 'admin', status: 'logged-in', userId: 'a1' });

describe('authorizeRoute', () => {
    it('lets public routes through without loading the session', async () => {
        const fetchMe = vi.fn(async () => loggedIn);
        const openLogin = vi.fn();
        const result = await authorizeRoute(
            route('/room/x'),
            { fetchMe, session: ref(session({})) },
            openLogin,
        );
        expect(result).toBe(true);
        expect(fetchMe).not.toHaveBeenCalled();
        expect(openLogin).not.toHaveBeenCalled();
    });

    it('goes home and opens login for the page asked for, when /api/me answers 401', async () => {
        const openLogin = vi.fn();
        const result = await authorizeRoute(
            route('/account', { requiresAuth: true }),
            {
                fetchMe: async () => {
                    throw new ApiError('not-authenticated', 'Log in first.');
                },
                session: ref(session({})),
            },
            openLogin,
        );
        expect(result).toEqual({ path: '/' });
        expect(openLogin).toHaveBeenCalledWith('/account');
    });

    it('lets a session route through without opening login, when /api/me answers 500', async () => {
        const openLogin = vi.fn();
        const result = await authorizeRoute(
            route('/account', { requiresAuth: true }),
            {
                fetchMe: async () => {
                    throw new ApiError('me-failed', 'Session lookup failed (HTTP 500).');
                },
                session: ref(session({})),
            },
            openLogin,
        );
        expect(result).toBe(true);
        expect(openLogin).not.toHaveBeenCalled();
    });

    it('lets a session route through without opening login, when /api/me cannot be reached', async () => {
        const openLogin = vi.fn();
        const result = await authorizeRoute(
            route('/account', { requiresAuth: true }),
            {
                fetchMe: async () => {
                    throw new ApiError('network-error', 'Could not reach the server.');
                },
                session: ref(session({})),
            },
            openLogin,
        );
        expect(result).toBe(true);
        expect(openLogin).not.toHaveBeenCalled();
    });

    it('keeps an admin route closed, without opening login, when /api/me fails with 500', async () => {
        const openLogin = vi.fn();
        const result = await authorizeRoute(
            route('/admin', { requiresAdmin: true, requiresAuth: true }),
            {
                fetchMe: async () => {
                    throw new ApiError('me-failed', 'Session lookup failed (HTTP 500).');
                },
                session: ref(session({})),
            },
            openLogin,
        );
        expect(result).toEqual({ path: '/' });
        expect(openLogin).not.toHaveBeenCalled();
    });

    it('lets a logged-in session through', async () => {
        const current = ref(session({}));
        const openLogin = vi.fn();
        const result = await authorizeRoute(
            route('/account', { requiresAuth: true }),
            {
                // The real fetchMe stores the answer in the session ref.
                fetchMe: async () => {
                    current.value = loggedIn;
                    return loggedIn;
                },
                session: current,
            },
            openLogin,
        );
        expect(result).toBe(true);
        expect(openLogin).not.toHaveBeenCalled();
    });

    it('sends a logged-in non-admin home without opening login', async () => {
        const openLogin = vi.fn();
        const result = await authorizeRoute(
            route('/admin', { requiresAdmin: true, requiresAuth: true }),
            { fetchMe: async () => loggedIn, session: ref(loggedIn) },
            openLogin,
        );
        expect(result).toEqual({ path: '/' });
        expect(openLogin).not.toHaveBeenCalled();
    });

    it('lets an admin into admin routes', async () => {
        const result = await authorizeRoute(
            route('/admin', { requiresAdmin: true, requiresAuth: true }),
            { fetchMe: async () => admin, session: ref(admin) },
            vi.fn(),
        );
        expect(result).toBe(true);
    });
});

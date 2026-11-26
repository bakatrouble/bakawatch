import { describe, expect, it, vi } from 'vitest';
import { ref } from 'vue';
import type { RouteLocationNormalizedLoaded } from 'vue-router';
import type { Session } from '../composables/useSession';
import { authorizeRoute } from './auth-guard';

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
        const result = await authorizeRoute(route('/room/x'), {
            session: ref(session({})),
            fetchMe,
        });
        expect(result).toBe(true);
        expect(fetchMe).not.toHaveBeenCalled();
    });

    it('redirects to login, not rejects, when the session load fails', async () => {
        const result = await authorizeRoute(route('/account', { requiresAuth: true }), {
            session: ref(session({})),
            fetchMe: async () => {
                throw new Error('HTTP 500');
            },
        });
        expect(result).toEqual({ path: '/login', query: { redirect: '/account' } });
    });

    it('lets a logged-in session through', async () => {
        const current = ref(session({}));
        const result = await authorizeRoute(route('/account', { requiresAuth: true }), {
            session: current,
            // The real fetchMe stores the answer in the session ref.
            fetchMe: async () => {
                current.value = loggedIn;
                return loggedIn;
            },
        });
        expect(result).toBe(true);
    });

    it('redirects a non-admin away from admin routes', async () => {
        const result = await authorizeRoute(
            route('/admin', { requiresAuth: true, requiresAdmin: true }),
            { session: ref(loggedIn), fetchMe: async () => loggedIn },
        );
        expect(result).toEqual({ path: '/login', query: { redirect: '/admin' } });
    });

    it('lets an admin into admin routes', async () => {
        const result = await authorizeRoute(
            route('/admin', { requiresAuth: true, requiresAdmin: true }),
            { session: ref(admin), fetchMe: async () => admin },
        );
        expect(result).toBe(true);
    });
});

// Guard for routes that need a session. A failed GET /api/me sends the visitor
// to the login page, the same as a logged-out session, so navigation never
// rejects.
import type { Ref } from 'vue';
import type { RouteLocationNormalizedLoaded, RouteLocationRaw } from 'vue-router';
import type { Session } from '../composables/useSession';

export interface SessionSource {
    session: Ref<Session>;
    fetchMe: () => Promise<Session>;
}

export async function authorizeRoute(
    to: RouteLocationNormalizedLoaded,
    source: SessionSource,
): Promise<true | RouteLocationRaw> {
    if (!to.meta.requiresAuth) {
        return true;
    }
    const login: RouteLocationRaw = { path: '/login', query: { redirect: to.fullPath } };
    if (source.session.value.status !== 'logged-in') {
        try {
            await source.fetchMe();
        } catch {
            return login;
        }
    }
    if (source.session.value.status !== 'logged-in') {
        return login;
    }
    if (to.meta.requiresAdmin && source.session.value.role !== 'admin') {
        return login;
    }
    return true;
}

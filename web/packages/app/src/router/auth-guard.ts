// Guard for routes that need a session. A visitor without a session is sent to
// '/' and the login modal opens there, remembering the page asked for so a
// successful login goes to it. A failed GET /api/me counts as logged out, so
// navigation never rejects.

import type { Session } from '@bakawatch/core/composables/useSession.ts';
import type { Ref } from 'vue';
import type { RouteLocationNormalizedLoaded, RouteLocationRaw } from 'vue-router';

interface SessionSource {
    session: Ref<Session>;
    fetchMe: () => Promise<Session>;
}

async function ensureSession(source: SessionSource): Promise<void> {
    if (source.session.value.status === 'logged-in') {
        return;
    }
    try {
        await source.fetchMe();
    } catch {
        // Treated as logged out below.
    }
}

export async function authorizeRoute(
    to: RouteLocationNormalizedLoaded,
    source: SessionSource,
    openLogin: (target: string) => void,
): Promise<true | RouteLocationRaw> {
    if (!to.meta.requiresAuth) {
        return true;
    }
    await ensureSession(source);
    if (source.session.value.status !== 'logged-in') {
        openLogin(to.fullPath);
        return { path: '/' };
    }
    if (to.meta.requiresAdmin && source.session.value.role !== 'admin') {
        return { path: '/' };
    }
    return true;
}

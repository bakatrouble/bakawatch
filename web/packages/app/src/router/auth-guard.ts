// Guard for routes that need a session. A visitor without a session is sent to
// '/' and the login modal opens there, remembering the page asked for so a
// successful login goes to it. Only a 401 from GET /api/me counts as logged
// out. Any other failed lookup (server error, no answer) lets a plain
// session route through, so the visitor is not logged out by an outage;
// an admin route still needs the admin role, which an unknown session lacks.

import { ApiError } from '@bakawatch/api/types.ts';
import type { Session } from '@bakawatch/core/composables/useSession.ts';
import { guardedAsync } from '@bakawatch/shared/utils/guard.ts';
import type { Ref } from 'vue';
import type { RouteLocationNormalizedLoaded, RouteLocationRaw } from 'vue-router';

interface SessionSource {
    session: Ref<Session>;
    fetchMe: () => Promise<Session>;
}

// 'logged-in' and 'anonymous' are answers; 'unknown' is a failed lookup.
type SessionOutcome = 'logged-in' | 'anonymous' | 'unknown';

async function ensureSession(source: SessionSource): Promise<SessionOutcome> {
    if (source.session.value.status === 'logged-in') {
        return 'logged-in';
    }
    return guardedAsync<SessionOutcome>(
        async () => {
            const me = await source.fetchMe();
            return me.status === 'logged-in' ? 'logged-in' : 'anonymous';
        },
        (error) => {
            console.error('session load for route guard failed', error);
            return error instanceof ApiError && error.code === 'not-authenticated'
                ? 'anonymous'
                : 'unknown';
        },
    );
}

export async function authorizeRoute(
    to: RouteLocationNormalizedLoaded,
    source: SessionSource,
    openLogin: (target: string) => void,
): Promise<true | RouteLocationRaw> {
    if (!to.meta.requiresAuth) {
        return true;
    }
    const outcome = await ensureSession(source);
    if (outcome === 'anonymous') {
        openLogin(to.fullPath);
        return { path: '/' };
    }
    // An unknown session has no role, so an admin route still turns it away.
    if (to.meta.requiresAdmin && source.session.value.role !== 'admin') {
        return { path: '/' };
    }
    return true;
}

// Global session state backed by GET /api/me (real client, src/api/http/).
// Pinia Colada backs the query cache: fetchMe/applyMe seed the ['me']
// entry so query consumers stay consistent, while the store stays the
// source of truth for guards and pages (same public API as before).

import { api, type MeResponse } from '@bakawatch/api/index.ts';
import { queryKeys } from '@bakawatch/api/queries.ts';
import { useQueryCache } from '@pinia/colada';
import { defineStore } from 'pinia';
import { ref } from 'vue';

export interface Session extends MeResponse {
    status: 'anonymous' | 'logged-in';
}

function toSession(me: MeResponse): Session {
    return { ...me, status: me.userId === null ? 'anonymous' : 'logged-in' };
}

function anonymousSession(): Session {
    return toSession({
        userId: null,
        username: null,
        displayName: null,
        role: null,
        loginMethods: [],
        hasPassword: false,
        canCreateRooms: true,
        canChooseSlug: false,
    });
}

export const useSessionStore = defineStore('session', () => {
    const session = ref<Session>(anonymousSession());
    // False until the first GET /api/me answers (or fails). Until then the session
    // is a placeholder, so the header shows a skeleton instead of the logged-out controls.
    const known = ref(false);
    let initial: Promise<void> | null = null;

    async function fetchMe(): Promise<Session> {
        try {
            const me = await api.me.getMe();
            useQueryCache().setQueryData([...queryKeys.me], me);
            session.value = toSession(me);
            return session.value;
        } finally {
            known.value = true;
        }
    }

    function applyMe(me: MeResponse): Session {
        useQueryCache().setQueryData([...queryKeys.me], me);
        session.value = toSession(me);
        known.value = true;
        return session.value;
    }

    // The first session load, shared by every caller that mounts before it
    // answers. Resolves once the session is known (a failed load counts too).
    function ensureKnown(): Promise<void> {
        if (known.value) {
            return Promise.resolve();
        }
        initial ??= fetchMe().then(
            () => undefined,
            () => undefined,
        );
        return initial;
    }

    return { session, known, fetchMe, applyMe, ensureKnown };
});

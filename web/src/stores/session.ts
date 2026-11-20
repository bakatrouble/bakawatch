// Global session state backed by GET /api/me (real client, src/api/http/).
// Pinia Colada backs the query cache: fetchMe/applyMe seed the ['me']
// entry so query consumers stay consistent, while the store stays the
// source of truth for guards and pages (same public API as before).
import { useQueryCache } from '@pinia/colada';
import { defineStore } from 'pinia';
import { ref } from 'vue';
import { api, type MeResponse } from '../api';
import { queryKeys } from '../api/queries';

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

    async function fetchMe(): Promise<Session> {
        const me = await api.me.getMe();
        useQueryCache().setQueryData([...queryKeys.me], me);
        session.value = toSession(me);
        return session.value;
    }

    function applyMe(me: MeResponse): Session {
        useQueryCache().setQueryData([...queryKeys.me], me);
        session.value = toSession(me);
        return session.value;
    }

    return { session, fetchMe, applyMe };
});

// Thin wrapper over the Pinia session store; callers use useSession().
import { storeToRefs } from 'pinia';
import { type Session, useSessionStore } from '../stores/session';

export type { Session };

export function useSession() {
    const store = useSessionStore();
    const { session, known } = storeToRefs(store);
    return {
        session,
        known,
        fetchMe: store.fetchMe,
        applyMe: store.applyMe,
        ensureKnown: store.ensureKnown,
    };
}

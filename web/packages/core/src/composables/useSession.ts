// Thin wrapper over the Pinia session store; callers use useSession().
import { storeToRefs } from 'pinia';

import { useSessionStore } from '../stores/session';

export type { Session } from '../stores/session';

export function useSession() {
    const store = useSessionStore();
    const { session, known } = storeToRefs(store);
    return {
        applyMe: store.applyMe,
        ensureKnown: store.ensureKnown,
        fetchMe: store.fetchMe,
        known,
        session,
    };
}

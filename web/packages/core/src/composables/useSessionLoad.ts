// Session load for a page's connect step. A failed GET /api/me is reported
// through `failed`, so the page can show a retry state instead of waiting
// on its loading text forever.
import { ref } from 'vue';

import type { Session } from './useSession';

export function useSessionLoad(fetchMe: () => Promise<Session>) {
    const failed = ref(false);

    // Resolves with the session, or null after a failed load (then `failed` is set).
    async function load(): Promise<Session | null> {
        try {
            const me = await fetchMe();
            failed.value = false;
            return me;
        } catch {
            failed.value = true;
            return null;
        }
    }

    return { failed, load };
}

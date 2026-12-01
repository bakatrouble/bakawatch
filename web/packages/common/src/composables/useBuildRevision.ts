import { API_BASE } from '@bakawatch/api/http/shared.ts';
import { type Ref, ref } from 'vue';

/** The server's git revision: `unknown` until `GET /api/version` answers, and when it does not. */
const revision = ref('unknown');
let request: Promise<void> | null = null;

/**
 * The server's git revision, read from `GET /api/version`. The request is sent
 * once per page load; the returned ref updates when it answers.
 */
export function useBuildRevision(): Ref<string> {
    if (request === null) {
        request = fetch(`${API_BASE}/api/version`, { credentials: 'same-origin' })
            .then(async (response) => {
                if (!response.ok) {
                    return;
                }
                const body = (await response.json()) as { revision?: unknown };
                if (typeof body.revision === 'string' && body.revision !== '') {
                    revision.value = body.revision;
                }
            })
            .catch(() => {
                // The footer is informational: keep `unknown`.
            });
    }
    return revision;
}

import { guarded } from './guard.ts';
// The page's localStorage, or null when it is absent (no DOM) or blocked (private mode, quota).
export function localStorageOrNull(): Storage | null {
    return guarded(
        'localStorage access failed',
        () => {
            const candidate = globalThis.localStorage;
            if (!candidate || typeof candidate.getItem !== 'function') {
                return null;
            }
            return candidate;
        },
        null,
    );
}

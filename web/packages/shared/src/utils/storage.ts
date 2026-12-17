// The page's localStorage, or null when it is absent (no DOM) or blocked (private mode, quota).
export function localStorageOrNull(): Storage | null {
    try {
        const candidate = globalThis.localStorage;
        if (!candidate || typeof candidate.getItem !== 'function') {
            return null;
        }
        return candidate;
    } catch (error) {
        console.error('localStorage access failed', error);
        return null;
    }
}

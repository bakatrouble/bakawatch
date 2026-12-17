// Runs `fn`. When it throws, logs the error under `label` and returns `fallback` instead. For
// calls into a player engine that can fail while the engine is rebuilding: the caller carries on,
// and the next update retries.
export function guarded<T>(label: string, fn: () => T, fallback: T): T {
    try {
        return fn();
    } catch (error) {
        console.error(label, error);
        return fallback;
    }
}

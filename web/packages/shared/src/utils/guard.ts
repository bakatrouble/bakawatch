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

// The async form: awaits `fn`; when it rejects, the result is `onError(error)`. For calls that
// report failures through their return value, so the caller does not repeat the try/catch.
export async function guardedAsync<T>(
    fn: () => Promise<T>,
    onError: (error: unknown) => T,
): Promise<T> {
    try {
        return await fn();
    } catch (error) {
        return onError(error);
    }
}

// Runs async passes one after another. Each call queues behind the one before it, so two passes
// that start in the same tick never overlap: the second one sees the first one's result. A pass
// that fails is reported to `onError` and does not stop the passes queued after it.
export function serialized(
    run: () => Promise<void>,
    onError: (error: unknown) => void,
): () => Promise<void> {
    let tail: Promise<void> = Promise.resolve();
    return () => {
        tail = tail.then(run).catch(onError);
        return tail;
    };
}

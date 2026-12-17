// Remembers the play and pause that this viewer just applied from the room, so the state change
// the player reports for it is not sent back to the room as the viewer's own action. Each kind
// has its own window: a room play followed by a room pause keeps both echoes pending.
export type EchoKind = 'play' | 'pause';

export function createEchoGate(windowMs: number, now: () => number = Date.now) {
    const until = new Map<EchoKind, number>();
    return {
        // The room applied `kind`: its echo is expected for the next `windowMs`.
        mark(kind: EchoKind): void {
            until.set(kind, now() + windowMs);
        },
        // True once for a `kind` that is still expected; the echo is consumed either way.
        take(kind: EchoKind): boolean {
            const deadline = until.get(kind);
            until.delete(kind);
            return deadline !== undefined && now() < deadline;
        },
    };
}

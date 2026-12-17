import { describe, expect, it } from 'vitest';

import { createEchoGate } from '../src/echo-gate';

function clock(start = 0) {
    let at = start;
    return {
        advance: (ms: number) => {
            at += ms;
        },
        now: () => at,
    };
}

describe('createEchoGate', () => {
    it('takes a marked echo once, inside its window', () => {
        const time = clock();
        const gate = createEchoGate(750, time.now);
        gate.mark('play');
        expect(gate.take('play')).toBe(true);
        expect(gate.take('play')).toBe(false);
    });

    it('does not take an echo that was never marked', () => {
        const gate = createEchoGate(750, clock().now);
        expect(gate.take('pause')).toBe(false);
    });

    it('expires an echo after its window, so a viewer action is sent', () => {
        const time = clock();
        const gate = createEchoGate(750, time.now);
        gate.mark('pause');
        time.advance(750);
        expect(gate.take('pause')).toBe(false);
    });

    it('keeps both echoes when the room plays then pauses within the window', () => {
        // The regression: one slot used to lose the play echo, so the room got a play back.
        const time = clock();
        const gate = createEchoGate(750, time.now);
        gate.mark('play');
        time.advance(100);
        gate.mark('pause');
        time.advance(100);
        expect(gate.take('play')).toBe(true);
        expect(gate.take('pause')).toBe(true);
    });

    it('a second mark of the same kind restarts its window', () => {
        const time = clock();
        const gate = createEchoGate(750, time.now);
        gate.mark('play');
        time.advance(700);
        gate.mark('play');
        time.advance(700);
        expect(gate.take('play')).toBe(true);
    });
});

import type { RoomSocket } from '@bakawatch/api/realtime/ws.ts';
import type { PresenceSnapshot } from '@bakawatch/player/sync.ts';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { usePresenceReporter } from '../../src/composables/usePresenceReporter';

// vueuse starts its interval only when a window exists, and it decides that
// when it is imported. The node test environment has none, so a stub is set
// first; the poll then runs on the fake timers.
vi.hoisted(() => {
    Object.assign(globalThis, {
        document: { createElement: () => ({ style: {} }) },
        window: {},
    });
});

function makeSocket() {
    const send = vi.fn((_message: unknown) => true);
    return { send, socket: { send } as unknown as RoomSocket };
}

function reporterFor(
    socket: RoomSocket,
    player: { getPresenceState: () => PresenceSnapshot | null } | null,
) {
    return usePresenceReporter({
        canSend: () => true,
        getPlayer: () => player,
        getRoomId: () => 'room-1',
        isJoined: () => true,
        socket,
    });
}

function driftReporter() {
    const { socket, send } = makeSocket();
    const state: PresenceSnapshot = {
        currentTimeMs: 1000,
        error: null,
        loading: false,
        paused: false,
    };
    const reporter = reporterFor(socket, { getPresenceState: () => state });
    return { reporter, send, state };
}

function flipReporter() {
    const { socket, send } = makeSocket();
    const state: PresenceSnapshot = {
        currentTimeMs: 0,
        error: null,
        loading: false,
        paused: false,
    };
    const reporter = reporterFor(socket, { getPresenceState: () => state });
    return { reporter, send, state };
}

interface FlipOptions {
    apply: () => void;
    reporter: ReturnType<typeof reporterFor>;
    send: ReturnType<typeof makeSocket>['send'];
    times: number;
}

function flipAndExpect({ apply, reporter, send, times }: FlipOptions): void {
    apply();
    reporter.reportNow();
    expect(send).toHaveBeenCalledTimes(times);
}

describe('usePresenceReporter', () => {
    beforeEach(() => {
        vi.useFakeTimers();
        vi.setSystemTime(1_000_000);
    });

    afterEach(() => {
        vi.useRealTimers();
    });

    it('reports the idle state when no player exists, so a media-less viewer counts', () => {
        const { socket, send } = makeSocket();
        const reporter = reporterFor(socket, null);

        reporter.reportNow();

        expect(send).toHaveBeenCalledTimes(1);
        expect(send).toHaveBeenCalledWith({
            currentTimeMs: 0,
            error: null,
            loading: false,
            paused: true,
            roomId: 'room-1',
            type: 'participant:update',
        });
    });

    it('keeps the idle heartbeat going on the cadence while no player exists', () => {
        const { socket, send } = makeSocket();
        const reporter = reporterFor(socket, null);

        reporter.reportNow();
        // Inside the 2000 ms heartbeat window nothing new goes out.
        vi.setSystemTime(1_000_000 + 1999);
        reporter.reportNow();
        expect(send).toHaveBeenCalledTimes(1);

        vi.setSystemTime(1_000_000 + 2000);
        reporter.reportNow();
        expect(send).toHaveBeenCalledTimes(2);
        expect(send).toHaveBeenLastCalledWith(
            expect.objectContaining({ paused: true, type: 'participant:update' }),
        );
    });

    it('heartbeats from the 500 ms poll once 2000 ms have passed since the last send', () => {
        const { socket, send } = makeSocket();
        reporterFor(socket, null);

        // The first poll has nothing sent yet, so it sends.
        vi.advanceTimersByTime(500);
        expect(send).toHaveBeenCalledTimes(1);
        // 1500 ms after that send: still inside the heartbeat window.
        vi.advanceTimersByTime(1500);
        expect(send).toHaveBeenCalledTimes(1);
        // 2000 ms after that send: the heartbeat goes out.
        vi.advanceTimersByTime(500);
        expect(send).toHaveBeenCalledTimes(2);
    });

    it('reports the player state when a player exists', () => {
        const { socket, send } = makeSocket();
        const state: PresenceSnapshot = {
            currentTimeMs: 4321,
            error: null,
            loading: false,
            paused: false,
        };
        const reporter = reporterFor(socket, { getPresenceState: () => state });

        reporter.reportNow();

        expect(send).toHaveBeenCalledWith(
            expect.objectContaining({ currentTimeMs: 4321, paused: false }),
        );
    });

    it('sends at once when the playhead drifts 750 ms, and not before', () => {
        const { reporter, send, state } = driftReporter();

        reporter.reportNow();
        state.currentTimeMs = 1749;
        reporter.reportNow();
        expect(send).toHaveBeenCalledTimes(1);
        state.currentTimeMs = 1750;
        reporter.reportNow();
        expect(send).toHaveBeenCalledTimes(2);
        expect(send).toHaveBeenLastCalledWith(expect.objectContaining({ currentTimeMs: 1750 }));
    });

    it('sends at once when paused, loading or the error flips', () => {
        const { reporter, send, state } = flipReporter();

        reporter.reportNow();
        flipAndExpect({
            apply: () => {
                state.paused = true;
            },
            reporter,
            send,
            times: 2,
        });
        flipAndExpect({
            apply: () => {
                state.loading = true;
            },
            reporter,
            send,
            times: 3,
        });
        flipAndExpect({
            apply: () => {
                state.error = 'decode failed';
            },
            reporter,
            send,
            times: 4,
        });
        expect(send).toHaveBeenLastCalledWith(
            expect.objectContaining({ error: 'decode failed', loading: true, paused: true }),
        );
    });

    it('sends nothing while the player has no state yet, then reports it once it has one', () => {
        const { socket, send } = makeSocket();
        let state: PresenceSnapshot | null = null;
        const reporter = reporterFor(socket, { getPresenceState: () => state });

        reporter.reportNow();
        expect(send).not.toHaveBeenCalled();

        state = { currentTimeMs: 4000, error: null, loading: false, paused: false };
        reporter.reportNow();
        expect(send).toHaveBeenCalledTimes(1);
        expect(send).toHaveBeenLastCalledWith(
            expect.objectContaining({ currentTimeMs: 4000, paused: false }),
        );
    });

    it('sends nothing and logs the error when reading the player state throws', () => {
        const consoleError = vi.spyOn(console, 'error').mockImplementation(() => undefined);
        const { socket, send } = makeSocket();
        const failure = new Error('player rebuilding');
        const reporter = reporterFor(socket, {
            getPresenceState: () => {
                throw failure;
            },
        });

        reporter.reportNow();

        expect(send).not.toHaveBeenCalled();
        expect(consoleError).toHaveBeenCalledWith(expect.any(String), failure);
        consoleError.mockRestore();
    });
});

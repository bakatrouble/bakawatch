import type { RoomSocket } from '@bakawatch/api/realtime/ws.ts';
import type { PresenceSnapshot } from '@bakawatch/player/sync.ts';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { usePresenceReporter } from '../../src/composables/usePresenceReporter';

// vueuse starts its interval only when a window exists, and it decides that
// when it is imported. The node test environment has none, so a stub is set
// first; the poll then runs on the fake timers.
vi.hoisted(() => {
    Object.assign(globalThis, {
        window: {},
        document: { createElement: () => ({ style: {} }) },
    });
});

function makeSocket() {
    const send = vi.fn((_message: unknown) => true);
    return { socket: { send } as unknown as RoomSocket, send };
}

function reporterFor(
    socket: RoomSocket,
    player: { getPresenceState: () => PresenceSnapshot | null } | null,
) {
    return usePresenceReporter({
        socket,
        getRoomId: () => 'room-1',
        getPlayer: () => player,
        isJoined: () => true,
        canSend: () => true,
    });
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
            type: 'participant:update',
            roomId: 'room-1',
            paused: true,
            loading: false,
            error: null,
            currentTimeMs: 0,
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
            expect.objectContaining({ type: 'participant:update', paused: true }),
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
            paused: false,
            loading: false,
            error: null,
            currentTimeMs: 4321,
        };
        const reporter = reporterFor(socket, { getPresenceState: () => state });

        reporter.reportNow();

        expect(send).toHaveBeenCalledWith(
            expect.objectContaining({ paused: false, currentTimeMs: 4321 }),
        );
    });

    it('sends at once when the playhead drifts 750 ms, and not before', () => {
        const { socket, send } = makeSocket();
        const state: PresenceSnapshot = {
            paused: false,
            loading: false,
            error: null,
            currentTimeMs: 1000,
        };
        const reporter = reporterFor(socket, { getPresenceState: () => state });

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
        const { socket, send } = makeSocket();
        const state: PresenceSnapshot = {
            paused: false,
            loading: false,
            error: null,
            currentTimeMs: 0,
        };
        const reporter = reporterFor(socket, { getPresenceState: () => state });

        reporter.reportNow();
        state.paused = true;
        reporter.reportNow();
        expect(send).toHaveBeenCalledTimes(2);
        state.loading = true;
        reporter.reportNow();
        expect(send).toHaveBeenCalledTimes(3);
        state.error = 'decode failed';
        reporter.reportNow();
        expect(send).toHaveBeenCalledTimes(4);
        expect(send).toHaveBeenLastCalledWith(
            expect.objectContaining({ paused: true, loading: true, error: 'decode failed' }),
        );
    });

    it('falls back to the idle state when the player has no state yet', () => {
        const { socket, send } = makeSocket();
        const reporter = reporterFor(socket, { getPresenceState: () => null });

        reporter.reportNow();

        expect(send).toHaveBeenCalledWith(
            expect.objectContaining({ paused: true, currentTimeMs: 0 }),
        );
    });
});

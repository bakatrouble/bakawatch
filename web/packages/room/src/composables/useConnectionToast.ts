// Socket connection as a toast: the first connect stays quiet for a second so
// a normal page load never flashes a notice; a dropped connection shows one
// in-progress "Reconnecting..." toast until the socket opens again, then a short
// "Reconnected" toast. Nothing stays on screen once the socket is open.
import type { SocketStatus } from '@bakawatch/api/realtime/ws.ts';
import { useRoomToast } from '@bakawatch/shared/composables/useRoomToast.ts';

const CONNECTION_TOAST_ID = 'room-connection';
// A first connect that succeeds faster than this never speaks.
const FIRST_CONNECT_NOTICE_MS = 1000;

interface ConnectionToastOptions {
    // What the description says the socket belongs to, e.g. "the room".
    label?: string;
}

interface ConnectionToastState {
    toasts: ReturnType<typeof useRoomToast>;
    label: string;
    connectedOnce: boolean;
    shown: boolean;
    timer: ReturnType<typeof setTimeout> | null;
}

export function useConnectionToast(options: ConnectionToastOptions = {}) {
    const state: ConnectionToastState = {
        connectedOnce: false,
        label: options.label ?? 'the room',
        shown: false,
        timer: null,
        toasts: useRoomToast(),
    };

    return {
        dispose: () => clear(state),
        onStatus: (status: SocketStatus) => onStatus(state, status),
    };
}

function stopTimer(state: ConnectionToastState): void {
    if (state.timer !== null) {
        clearTimeout(state.timer);
        state.timer = null;
    }
}

function show(state: ConnectionToastState, description: string): void {
    stopTimer(state);
    state.shown = true;
    state.toasts.progress(CONNECTION_TOAST_ID, {
        description,
        title: 'Reconnecting...',
    });
}

function clear(state: ConnectionToastState): void {
    stopTimer(state);
    if (!state.shown) {
        return;
    }
    state.shown = false;
    state.toasts.clearProgress(CONNECTION_TOAST_ID);
}

function onStatus(state: ConnectionToastState, status: SocketStatus): void {
    if (status === 'open') {
        onOpen(state);
        return;
    }
    if (status === 'closed') {
        clear(state);
        return;
    }
    if (status === 'reconnecting' || state.connectedOnce) {
        show(state, `The connection to ${state.label} dropped. Retrying.`);
        return;
    }
    scheduleFirstNotice(state);
}

function onOpen(state: ConnectionToastState): void {
    const reconnected = state.connectedOnce;
    clear(state);
    state.connectedOnce = true;
    if (reconnected) {
        state.toasts.success('Reconnected', `You are back in ${state.label}.`);
    }
}

function scheduleFirstNotice(state: ConnectionToastState): void {
    // First connect: only speak when it takes long enough to notice.
    stopTimer(state);
    state.timer = setTimeout(() => {
        state.timer = null;
        show(state, `Still connecting to ${state.label}.`);
    }, FIRST_CONNECT_NOTICE_MS);
}

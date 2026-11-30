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

export function useConnectionToast(options: ConnectionToastOptions = {}) {
    const toasts = useRoomToast();
    const label = options.label ?? 'the room';
    let connectedOnce = false;
    let shown = false;
    let timer: ReturnType<typeof setTimeout> | null = null;

    function stopTimer(): void {
        if (timer !== null) {
            clearTimeout(timer);
            timer = null;
        }
    }

    function show(description: string): void {
        stopTimer();
        shown = true;
        toasts.progress(CONNECTION_TOAST_ID, { title: 'Reconnecting...', description });
    }

    function clear(): void {
        stopTimer();
        if (!shown) {
            return;
        }
        shown = false;
        toasts.clearProgress(CONNECTION_TOAST_ID);
    }

    function onStatus(status: SocketStatus): void {
        if (status === 'open') {
            const reconnected = connectedOnce;
            clear();
            connectedOnce = true;
            if (reconnected) {
                toasts.success('Reconnected', `You are back in ${label}.`);
            }
            return;
        }
        if (status === 'closed') {
            clear();
            return;
        }
        if (status === 'reconnecting' || connectedOnce) {
            show(`The connection to ${label} dropped. Retrying.`);
            return;
        }
        // First connect: only speak when it takes long enough to notice.
        stopTimer();
        timer = setTimeout(() => {
            timer = null;
            show(`Still connecting to ${label}.`);
        }, FIRST_CONNECT_NOTICE_MS);
    }

    function dispose(): void {
        clear();
    }

    return { onStatus, dispose };
}

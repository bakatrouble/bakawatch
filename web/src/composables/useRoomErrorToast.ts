// Room-error toast: a small bottom-centre toast for every
// room:error on the room socket, alongside the page's inline error line
// (which stays untouched). Mounted by the room page; the toaster position
// lives on `u-app` in web/src/App.vue.
import { useToast } from '@nuxt/ui/composables';
import { onUnmounted } from 'vue';
import type { RoomSocket, WireMessage } from '../realtime/ws';
import { unwrapPayload } from './playlistMessages';

function asString(value: unknown): string | null {
    return typeof value === 'string' ? value : null;
}

function asFiniteNumber(value: unknown): number | null {
    return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

// Short English line for a room:error frame; null when the frame is not a
// room:error. Server error codes are unchanged — only the display text is
// mapped here. `rate_limited` appends the retry wait when the server sends
// `retryAfterMs`; every other code renders as a readable sentence.
export function describeRoomErrorToast(message: WireMessage): string | null {
    const frame = unwrapPayload(message);
    if (frame.type !== 'room:error') {
        return null;
    }
    const code = asString(frame.code) ?? 'room-error';
    if (code === 'rate_limited') {
        const retryMs = asFiniteNumber(frame.retryAfterMs);
        const wait =
            retryMs === null || retryMs <= 0
                ? ''
                : ` Try again in ${Math.max(1, Math.ceil(retryMs / 1000))}s.`;
        return `Too many actions; slow down a moment.${wait}`;
    }
    const readable = code.replace(/_/g, ' ').trim();
    if (readable === '') {
        return 'Room error.';
    }
    return `${readable.charAt(0).toUpperCase()}${readable.slice(1)}.`;
}

// Notifier for a failed REST action: the same toast as room:error, for the
// caller to hand to a composable that must not import the UI library itself.
export function useRoomActionToast(): (description: string) => void {
    const toast = useToast();
    return (description: string): void => {
        toast.add({ title: 'Room error', description, color: 'error' });
    };
}

export function useRoomErrorToast(socket: RoomSocket) {
    const toast = useToast();

    function onRoomError(message: WireMessage): void {
        const description = describeRoomErrorToast(message);
        if (description === null) {
            return;
        }
        toast.add({ title: 'Room error', description, color: 'error' });
    }

    const off = socket.on('room:error', onRoomError);
    onUnmounted(off);

    return { dispose: off };
}

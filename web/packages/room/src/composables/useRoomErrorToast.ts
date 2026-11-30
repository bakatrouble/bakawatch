// Room-error toast: a small bottom-centre toast for every
// room:error on the room socket. Mounted by the room page; the toaster
// position lives on <Toaster> in web/app/App.vue.

import type { RoomSocket, WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { unwrapPayload } from '@bakawatch/playlist/composables/playlistMessages.ts';
import { useRoomToast } from '@bakawatch/shared/composables/useRoomToast.ts';
import { onUnmounted } from 'vue';

function asString(value: unknown): string | null {
    return typeof value === 'string' ? value : null;
}

function asFiniteNumber(value: unknown): number | null {
    return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

function retryWait(retryMs: number | null): string {
    if (retryMs === null || retryMs <= 0) {
        return '';
    }
    return ` Try again in ${Math.max(1, Math.ceil(retryMs / 1000))}s.`;
}

function readableCode(code: string): string {
    const readable = code.replace(/_/g, ' ').trim();
    if (readable === '') {
        return 'Room error.';
    }
    return `${readable.charAt(0).toUpperCase()}${readable.slice(1)}.`;
}

// Short English line for a room:error frame; null when the frame is not a
// room:error. Server error codes are unchanged — only the display text is
// mapped here. `rate_limited` appends the retry wait when the server sends
// `retryAfterMs`; every other code renders as a readable sentence.
function describeRoomErrorToast(message: WireMessage): string | null {
    const frame = unwrapPayload(message);
    if (frame.type !== 'room:error') {
        return null;
    }
    const code = asString(frame.code) ?? 'room error';
    if (code === 'rate_limited') {
        return `Too many actions; slow down a moment.${retryWait(asFiniteNumber(frame.retryAfterMs))}`;
    }
    return readableCode(code);
}

// Notifier for a failed REST action: the same toast as room:error, for the
// caller to hand to a composable that must not import the UI library itself.
export function useRoomActionToast(): (description: string) => void {
    const toasts = useRoomToast();
    return (description: string): void => {
        toasts.error('Room error', description);
    };
}

interface RoomErrorToastOptions {
    // The room no longer exists (room_not_found): the caller leaves the page.
    onRoomMissing?: () => void;
}

export function useRoomErrorToast(socket: RoomSocket, options: RoomErrorToastOptions = {}) {
    const toasts = useRoomToast();

    function onRoomError(message: WireMessage): void {
        const description = describeRoomErrorToast(message);
        if (description === null) {
            return;
        }
        toasts.error('Room error', description);
        if (unwrapPayload(message).code === 'room_not_found') {
            options.onRoomMissing?.();
        }
    }

    const off = socket.on('room:error', onRoomError);
    onUnmounted(off);

    return { dispose: off };
}

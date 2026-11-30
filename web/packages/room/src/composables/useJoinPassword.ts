// Join-password gate: set when room:join is rejected with
// password_required / invalid_password; submit resends room:join with
// joinPassword through socket.retryJoin (same identity, memory only).

import type { RoomSocket, WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { unwrapPayload } from '@bakawatch/playlist/composables/usePlaylist.ts';
import { logRoomJoin } from '@bakawatch/shared/telemetry/events.ts';
import { ref } from 'vue';

export function useJoinPassword(
    socket: RoomSocket,
    setError: (text: string) => void,
    onOtherError: (message: WireMessage) => void,
    getRoomId?: () => string,
) {
    const needsPassword = ref(false);
    const passwordInvalid = ref(false);

    function onJoinRejected(message: WireMessage): void {
        const frame = unwrapPayload(message);
        const marker = frame.reason ?? frame.code ?? message.reason ?? message.code;
        const reason = typeof marker === 'string' ? marker : '';
        if (reason === 'password_required' || reason === 'invalid_password') {
            needsPassword.value = true;
            passwordInvalid.value = reason === 'invalid_password';
            setError('');
            logRoomJoin(reason, undefined, getRoomId?.());
            return;
        }
        onOtherError(message);
        logRoomJoin('rejected', reason === '' ? 'room-error' : reason, getRoomId?.());
    }

    function onPasswordSubmit(password: string): void {
        setError('');
        socket.retryJoin(password);
    }

    function onSnapshotSeen(): void {
        needsPassword.value = false;
        passwordInvalid.value = false;
        setError('');
    }

    return { needsPassword, passwordInvalid, onJoinRejected, onPasswordSubmit, onSnapshotSeen };
}

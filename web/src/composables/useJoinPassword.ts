// Join-password gate (PLAN §2.4, G10): set when room:join is rejected with
// password_required / invalid_password; submit resends room:join with
// joinPassword through socket.retryJoin (same identity, memory only).
import { ref } from 'vue';
import type { RoomSocket, WireMessage } from '../realtime/ws';
import { logRoomJoin } from '../telemetry/events';
import { unwrapPayload } from './usePlaylist';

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
        // Creation rejects (PLAN §2.8): anonymous creation is disabled
        // (create_forbidden), custom slugs need a login, and the custom slug
        // rules report taken/invalid.
        if (reason === 'create_forbidden') {
            setError('Room creation is disabled for guests right now. Log in first.');
            logRoomJoin('rejected', reason, getRoomId?.());
            return;
        }
        if (reason === 'custom_slug_requires_login') {
            setError('Custom slugs need a login. Use the random room button or log in.');
            logRoomJoin('rejected', reason, getRoomId?.());
            return;
        }
        if (reason === 'slug_taken') {
            setError('That slug is already taken.');
            logRoomJoin('rejected', reason, getRoomId?.());
            return;
        }
        if (reason === 'slug_invalid') {
            setError('That slug is not valid. Use 1–128 chars: a–z, 0–9, - or _.');
            logRoomJoin('rejected', reason, getRoomId?.());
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

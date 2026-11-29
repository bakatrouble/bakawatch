// Room join: the password gate plus the toast for a refused join. A rejection
// is a single event, so it is one error toast; the password prompt is an
// input and stays in the stage (see JoinPasswordPrompt).
import type { RoomSocket, WireMessage } from '../realtime/ws';
import { useJoinPassword } from './useJoinPassword';
import { useRoomToast } from './useRoomToast';

export function useRoomJoin(socket: RoomSocket, getRoomId: () => string) {
    const toasts = useRoomToast();

    // A join rejection outside the password gate: the server's text.
    function onJoinError(message: WireMessage): void {
        const detail = message.message;
        toasts.error(
            'Cannot join this room',
            typeof detail === 'string' && detail !== '' ? detail : 'Room error.',
        );
    }

    return useJoinPassword(
        socket,
        (text) => {
            if (text !== '') {
                toasts.error('Cannot join this room', text);
            }
        },
        onJoinError,
        getRoomId,
    );
}

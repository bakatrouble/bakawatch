import {
    type AnonymousRoomPair,
    type ParticipantRole,
    kickParticipant,
    updateParticipantRole,
} from '@bakawatch/api/http/rooms.ts';
import { useRoomToast } from '@bakawatch/shared/composables/useRoomToast.ts';
// Viewer-list moderation calls: the owner's role change and a kick. The
// server's refusal or failure message is shown as an error toast; success
// needs no local step, because the room's snapshot and presence fan-out
// bring the change to every viewer.
import { guardedAsync } from '@bakawatch/shared/utils/guard.ts';

export function useParticipantModeration(
    getRoomId: () => string,
    getAnonymousPair: () => AnonymousRoomPair | null,
) {
    const toasts = useRoomToast();

    async function run(title: string, action: () => Promise<unknown>): Promise<void> {
        await guardedAsync(
            () => action(),
            (error) => {
                const description = error instanceof Error ? error.message : `${title}.`;
                toasts.error(title, description);
            },
        );
    }

    function setRole(userId: string, role: ParticipantRole): Promise<void> {
        return run('Role not changed', () =>
            updateParticipantRole(getRoomId(), userId, role, getAnonymousPair()),
        );
    }

    function kick(userId: string): Promise<void> {
        return run('Viewer not removed', () =>
            kickParticipant(getRoomId(), userId, getAnonymousPair()),
        );
    }

    return { kick, setRole };
}

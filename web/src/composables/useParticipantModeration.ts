// Viewer-list moderation calls: the owner's role change and a kick. The
// server's refusal or failure message is shown as an error toast; success
// needs no local step, because the room's snapshot and presence fan-out
// bring the change to every viewer.
import { useToast } from '@nuxt/ui/composables';
import {
    type AnonymousRoomPair,
    kickParticipant,
    type ParticipantRole,
    updateParticipantRole,
} from '../api/http/rooms';

export function useParticipantModeration(
    getRoomId: () => string,
    getAnonymousPair: () => AnonymousRoomPair | null,
) {
    const toast = useToast();

    async function run(title: string, action: () => Promise<unknown>): Promise<void> {
        try {
            await action();
        } catch (err) {
            const description = err instanceof Error ? err.message : `${title}.`;
            toast.add({ title, description, color: 'error' });
        }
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

    return { setRole, kick };
}

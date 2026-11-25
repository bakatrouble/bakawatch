// Buffering wait as a toast: while the room holds for a stalled viewer, one
// in-progress toast names them and the owner gets "Play anyway" as its
// action. The note left when a viewer was dropped at the stall cap is a single
// auto-dismissing toast, not a state.
import { computed, watch } from 'vue';
import { stallNoticeText, waitingText } from '../player/buffering-wait';
import { serverNowEstimateMs } from '../player/server-clock';
import type { RoomPlayback } from '../player/sync';
import { useRoomToast } from './useRoomToast';

export const WAIT_TOAST_ID = 'room-wait';

export interface BufferingWaitToastOptions {
    playback: () => RoomPlayback | null;
    // Room viewers with their display names, in the order the strip lists them.
    presence: () => { userId: string; name: string }[];
    canRelease: () => boolean;
    onRelease: () => void;
}

export function useBufferingWaitToast(options: BufferingWaitToastOptions): void {
    const toasts = useRoomToast();

    // Name for a user id in the wait text: the viewers strip, then the raw id.
    function nameOf(userId: string): string {
        return options.presence().find((user) => user.userId === userId)?.name ?? userId;
    }

    // The wait's viewers (and whether this viewer may release it) are the
    // whole identity of the condition: a change updates the same toast.
    const waitKey = computed(() => {
        const wait = options.playback()?.wait ?? null;
        if (wait === null || wait.viewers.length === 0) {
            return null;
        }
        return `${options.canRelease() ? 'release' : 'hold'}:${wait.viewers.join(',')}`;
    });
    watch(waitKey, (key) => {
        const description = waitingText(options.playback()?.wait ?? null, nameOf);
        if (key === null || description === null) {
            toasts.clearProgress(WAIT_TOAST_ID);
            return;
        }
        toasts.progress(WAIT_TOAST_ID, {
            title: 'Playback is waiting',
            description,
            ...(options.canRelease()
                ? { action: { label: 'Play anyway', onClick: options.onRelease } }
                : {}),
        });
    });

    // One notice per stall event; the display window is measured on the room
    // clock so a late replay of the same notice stays quiet.
    const stallKey = computed(() => {
        const notice = options.playback()?.stallNotice ?? null;
        if (notice === null || notice.userIds.length === 0) {
            return null;
        }
        return `${notice.atMs}:${notice.userIds.join(',')}`;
    });
    watch(stallKey, (key) => {
        const notice = options.playback()?.stallNotice ?? null;
        if (key === null || notice === null) {
            return;
        }
        const description = stallNoticeText(notice, serverNowEstimateMs(), nameOf);
        if (description !== null) {
            toasts.warning('Playback resumed', description);
        }
    });
}

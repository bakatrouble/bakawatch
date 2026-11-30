// Buffering wait as a toast: while the room holds for a stalled viewer, one
// in-progress toast names them and the owner gets "Play anyway" as its
// action. The note left when a viewer was dropped at the stall cap is a single
// auto-dismissing toast, not a state.

import { stallNoticeText, waitingText } from '@bakawatch/player/buffering-wait.ts';
import { serverNowEstimateMs } from '@bakawatch/player/server-clock.ts';
import type { RoomPlayback } from '@bakawatch/player/sync.ts';
import { useRoomToast } from '@bakawatch/shared/composables/useRoomToast.ts';
import { computed, watch } from 'vue';

const WAIT_TOAST_ID = 'room-wait';

interface BufferingWaitToastOptions {
    playback: () => RoomPlayback | null;
    // Room viewers with their display names, in the order the strip lists them.
    presence: () => { userId: string; name: string }[];
    // This viewer's own user id. A wait on this viewer's own stall shows no toast.
    selfUserId: () => string | null;
    canRelease: () => boolean;
    onRelease: () => void;
}

export function useBufferingWaitToast(options: BufferingWaitToastOptions): void {
    const toasts = useRoomToast();

    // Name for a user id in the wait text: the viewers strip, then the raw id.
    function nameOf(userId: string): string {
        return options.presence().find((user) => user.userId === userId)?.name ?? userId;
    }

    // The wait as this viewer shows it. An owner keeps every viewer, self
    // included: the toast is their only way to release a wait their own
    // stall caused. Everyone else drops themselves: watching a toast about
    // your own buffering, with nothing to do about it, is not worth showing.
    function shownViewers(): string[] {
        const viewers = options.playback()?.wait?.viewers ?? [];
        if (options.canRelease()) {
            return viewers;
        }
        const self = options.selfUserId();
        return viewers.filter((id) => id !== self);
    }

    // The wait's viewers (and whether this viewer may release it) are the
    // whole identity of the condition: a change updates the same toast.
    const waitKey = computed(() => {
        const viewers = shownViewers();
        if (viewers.length === 0) {
            return null;
        }
        return `${options.canRelease() ? 'release' : 'hold'}:${viewers.join(',')}`;
    });
    watch(waitKey, (key) => {
        const wait = options.playback()?.wait ?? null;
        const description =
            wait === null ? null : waitingText({ ...wait, viewers: shownViewers() }, nameOf);
        if (key === null || description === null) {
            toasts.clearProgress(WAIT_TOAST_ID);
            return;
        }
        toasts.progress(WAIT_TOAST_ID, {
            title: 'Playback is waiting',
            description,
            testId: 'buffering-wait-toast',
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

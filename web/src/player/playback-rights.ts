// Whether this viewer may change the room's playback (play, pause, seek, speed). The server allows
// those only to owners and moderators (gate::can_mutate); the room page provides the flag and the
// player controls read it. Without a provider, controls stay enabled, as before.

import { type ComputedRef, computed, type InjectionKey, inject, provide } from 'vue';

export const PLAYBACK_RIGHTS: InjectionKey<ComputedRef<boolean>> = Symbol('playbackRights');

export function providePlaybackRights(canControl: ComputedRef<boolean>): void {
    provide(PLAYBACK_RIGHTS, canControl);
}

export function usePlaybackRights(): ComputedRef<boolean> {
    return inject(
        PLAYBACK_RIGHTS,
        computed(() => true),
    );
}

// Whether this viewer may change the room's playback (play, pause, seek, speed). The server allows
// those only to owners and moderators (gate::can_mutate); the room page provides the flag and the
// player controls read it. Without a provider, controls stay enabled, as before.
//
// The room page also provides the playback:rate sender, so a permitted Speed pick reaches the room.

import { type ComputedRef, computed, type InjectionKey, inject, provide } from 'vue';

export type RateSender = (rate: number) => void;

export const PLAYBACK_RIGHTS: InjectionKey<ComputedRef<boolean>> = Symbol('playbackRights');
export const PLAYBACK_RATE_SENDER: InjectionKey<RateSender> = Symbol('playbackRateSender');

export function providePlaybackRights(canControl: ComputedRef<boolean>): void {
    provide(PLAYBACK_RIGHTS, canControl);
}

export function usePlaybackRights(): ComputedRef<boolean> {
    return inject(
        PLAYBACK_RIGHTS,
        computed(() => true),
    );
}

export function providePlaybackRateSender(send: RateSender): void {
    provide(PLAYBACK_RATE_SENDER, send);
}

// Null when no page sends rates; the Speed pick then stays local.
export function usePlaybackRateSender(): RateSender | null {
    return inject(PLAYBACK_RATE_SENDER, null);
}

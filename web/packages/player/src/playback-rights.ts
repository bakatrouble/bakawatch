// Whether this viewer may change the room's playback (play, pause, seek, speed). The server allows
// those only to owners and co-hosts (gate::can_mutate); the room page provides the flag and the
// player controls read it. Without a provider, controls stay enabled, as before.
//
// The room page also provides the playback:rate sender, so a permitted Speed pick reaches the room.

import { type ComputedRef, type InjectionKey, computed, inject, provide } from 'vue';

export type RateSender = (rate: number) => void;

const PLAYBACK_RIGHTS: InjectionKey<ComputedRef<boolean>> = Symbol('playbackRights');
const PLAYBACK_RATE_SENDER: InjectionKey<RateSender> = Symbol('playbackRateSender');

export function providePlaybackRights(canControl: ComputedRef<boolean>): void {
    provide(PLAYBACK_RIGHTS, canControl);
}

export function usePlaybackRights(): ComputedRef<boolean> {
    return inject(
        PLAYBACK_RIGHTS,
        computed(() => true),
    );
}

// A viewer's start control, offered only while the browser refused the room's autoplay:
// `available` says the prompt is due, and `start` resumes the room's current playback
// (never an unsynced play). Provided by the room player.
export interface ViewerStart {
    available: ComputedRef<boolean>;
    start: () => void;
}

const VIEWER_START: InjectionKey<ViewerStart> = Symbol('viewerStart');

export function provideViewerStart(viewerStart: ViewerStart): void {
    provide(VIEWER_START, viewerStart);
}

export function useViewerStart(): ViewerStart | null {
    return inject(VIEWER_START, null);
}

export function providePlaybackRateSender(send: RateSender): void {
    provide(PLAYBACK_RATE_SENDER, send);
}

// Null when no page sends rates; the Speed pick then stays local.
export function usePlaybackRateSender(): RateSender | null {
    return inject(PLAYBACK_RATE_SENDER, null);
}

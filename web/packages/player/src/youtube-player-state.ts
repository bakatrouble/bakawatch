// What the YouTube iframe player reports to the room and the skin: the local playback state used
// for drift correction, the presence snapshot, the error text, and the player's options.
import type { LocalPlayback, PresenceSnapshot } from './sync';
import { YOUTUBE_PLAYER_STATE } from './youtube';
import { type YTPlayer, readClock, readDuration, readPlayerState } from './youtube-api';

// Chromeless (controls=0; the skin covers the standard features); modestbranding is deprecated
// (no effect, left unset); origin is the documented anti-hijack measure; rel=0 keeps endscreens
// on-channel.
export function youtubePlayerVars(origin: string): Record<string, number | string> {
    return { controls: 0, origin, playsinline: 1, rel: 0 };
}

/** The playback state for drift correction, or null before the clock is readable. */
export function localPlaybackOf(player: YTPlayer | null, buffering: boolean): LocalPlayback | null {
    const clock = readClock(player);
    if (!clock) {
        return null;
    }
    const state = readPlayerState(player);
    return {
        buffering,
        currentTimeSec: clock.timeSec,
        durationSec: readDuration(player),
        ended: state === YOUTUBE_PLAYER_STATE.ended,
        paused: state !== YOUTUBE_PLAYER_STATE.playing,
        playbackRate: clock.rate,
    };
}

/** The presence snapshot the room reads, or null before the clock is readable. */
export function presenceOf(
    player: YTPlayer | null,
    buffering: boolean,
    mediaError: string | null,
): PresenceSnapshot | null {
    const clock = readClock(player);
    if (!clock) {
        return null;
    }
    return {
        currentTimeMs: Math.max(0, Math.round(clock.timeSec * 1000)),
        error: mediaError,
        loading: buffering,
        paused: readPlayerState(player) !== YOUTUBE_PLAYER_STATE.playing,
    };
}

/** The error text the skin shows for a player error event. */
export function youtubeErrorMessage(data: unknown): string {
    return typeof data === 'number' ? `youtube error ${data}` : 'youtube error';
}

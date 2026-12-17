// Playback controls for the Video.js v10 wrapper (VideoJsPlayer.vue):
// play/pause/seek/rate primitives plus the state readers RoomPlayer maps
// upward. The media element (a native video element or hlsjs-video, which
// forwards the same media API) is read through `getMedia`, so mount/dispose in the
// component stay the single owner. Autoplay refusals are retried muted; only
// a refusal that survives the muted retry reports through
// `notifyAutoplayBlocked`, so the room can show a viewer start control.
import { markAutomaticMute } from '../../automatic-mute';
import { readAutoplaySignal } from '../../autoplay-signal';

export interface PlayableMedia extends HTMLElement {
    play: () => Promise<void>;
    pause: () => void;
    muted: boolean;
    volume: number;
    paused: boolean;
    currentTime: number;
    playbackRate: number;
}

function isNotAllowed(error: unknown): boolean {
    return (error as { name?: string } | null)?.name === 'NotAllowedError';
}

export function useVideoJsControls(
    getMedia: () => PlayableMedia | null,
    notifyAutoplayBlocked: () => void,
) {
    // Both attempts were refused. When the browser reports autoplay allowed, the
    // refusal is not a policy block: play once more and skip the prompt (the
    // room's clock re-check keeps retrying a paused element). Otherwise, or when
    // the browser reports nothing, the prompt shows.
    function reportRefused(): void {
        void readAutoplaySignal().then((signal) => {
            if (signal !== 'allowed') {
                notifyAutoplayBlocked();
                return;
            }
            const media = getMedia();
            try {
                media?.play().catch((error: unknown) => {
                    console.error('useVideoJsControls.reportRefused (promise):', error);
                    // Still refused: no prompt; the clock re-check retries.
                });
            } catch (error) {
                console.error('useVideoJsControls.reportRefused:', error);
                // Media mid-rebuild; the next room:control tick retries.
            }
        });
    }

    function play(): void {
        const media = getMedia();
        if (!media) {
            return;
        }
        try {
            const result = media.play();
            if (result && typeof result.catch === 'function') {
                result.catch((error: unknown) => {
                    if (!isNotAllowed(error)) {
                        console.error('useVideoJsControls.play (promise):', error);
                        return;
                    }
                    // Muted autoplay is allowed by browsers; a refusal that
                    // survives the muted retry leaves the element paused.
                    if (!media.muted) {
                        markAutomaticMute(media);
                    }
                    media.muted = true;
                    try {
                        const retry = media.play();
                        if (retry && typeof retry.catch === 'function') {
                            retry.catch((retryError: unknown) => {
                                if (isNotAllowed(retryError)) {
                                    reportRefused();
                                    return;
                                }
                                console.error(
                                    'useVideoJsControls.play retry (promise):',
                                    retryError,
                                );
                            });
                        }
                    } catch (retryStartError) {
                        console.error('useVideoJsControls.play retry:', retryStartError);
                        reportRefused();
                    }
                });
            }
        } catch (error) {
            console.error('useVideoJsControls.play:', error);
            // Media mid-rebuild; the next room:control tick retries.
        }
    }

    function pause(): void {
        const media = getMedia();
        try {
            media?.pause();
        } catch (error) {
            console.error('useVideoJsControls.pause:', error);
            // Media mid-rebuild; the next room:control tick retries.
        }
    }

    function seek(targetSec: number): void {
        const media = getMedia();
        if (!media) {
            return;
        }
        try {
            media.currentTime = Math.max(0, targetSec);
        } catch (error) {
            console.error('useVideoJsControls.seek:', error);
            // Media mid-rebuild; the next room:control tick retries.
        }
    }

    function setPlaybackRate(rate: number): void {
        const media = getMedia();
        if (!media || !Number.isFinite(rate) || rate <= 0) {
            return;
        }
        try {
            media.playbackRate = rate;
        } catch (error) {
            console.error('useVideoJsControls.setPlaybackRate:', error);
            // Media mid-rebuild; the next room:control tick retries.
        }
    }

    function paused(): boolean {
        try {
            return getMedia()?.paused ?? true;
        } catch (error) {
            console.error('useVideoJsControls.paused:', error);
            return true;
        }
    }

    function currentTimeSec(): number {
        try {
            const time = Number(getMedia()?.currentTime);
            return Number.isFinite(time) ? time : 0;
        } catch (error) {
            console.error('useVideoJsControls.currentTimeSec:', error);
            return 0;
        }
    }

    function playbackRateValue(): number {
        try {
            const rate = Number(getMedia()?.playbackRate);
            return Number.isFinite(rate) && rate > 0 ? rate : 1;
        } catch (error) {
            console.error('useVideoJsControls.playbackRateValue:', error);
            return 1;
        }
    }

    function getMediaElement(): HTMLVideoElement | null {
        const media = getMedia();
        if (media instanceof HTMLVideoElement) {
            return media;
        }
        // <hlsjs-video> is an autonomous element with an open shadow root
        // wrapping the real <video>; hand that out so callers keep the
        // HTMLVideoElement contract (textTracks, error, instanceof checks).
        try {
            const inner = media?.shadowRoot?.querySelector('video') ?? null;
            return inner instanceof HTMLVideoElement ? inner : null;
        } catch (error) {
            console.error('useVideoJsControls.getMediaElement:', error);
            return null;
        }
    }

    return {
        currentTimeSec,
        getMediaElement,
        pause,
        paused,
        play,
        playbackRateValue,
        seek,
        setPlaybackRate,
    };
}

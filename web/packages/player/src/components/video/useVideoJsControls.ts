// Playback controls for the Video.js v10 wrapper (VideoJsPlayer.vue):
// play/pause/seek/rate primitives plus the state readers RoomPlayer maps
// upward. The media element (a native video element or hlsjs-video, which
// forwards the same media API) is read through `getMedia`, so mount/dispose in the
// component stay the single owner. Autoplay refusals are retried muted; only
// a refusal that survives the muted retry reports through
// `notifyAutoplayBlocked`, so the room can show a viewer start control.
import { guarded } from '@bakawatch/shared/utils/guard.ts';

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
            // Media mid-rebuild; the next room:control tick retries.
            guarded(
                'useVideoJsControls.reportRefused:',
                () => {
                    media?.play().catch((error: unknown) => {
                        console.error('useVideoJsControls.reportRefused (promise):', error);
                        // Still refused: no prompt; the clock re-check retries.
                    });
                },
                undefined,
            );
        });
    }

    function play(): void {
        const media = getMedia();
        if (!media) {
            return;
        }
        // Media mid-rebuild; the next room:control tick retries.
        guarded(
            'useVideoJsControls.play:',
            () => {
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
                        const retried = guarded(
                            'useVideoJsControls.play retry:',
                            () => {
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
                                return true;
                            },
                            false,
                        );
                        if (!retried) {
                            reportRefused();
                        }
                    });
                }
            },
            undefined,
        );
    }

    // Engine calls below may fail while the media is rebuilding; the next room:control tick retries.
    function pause(): void {
        guarded('useVideoJsControls.pause:', () => getMedia()?.pause(), undefined);
    }

    function seek(targetSec: number): void {
        const media = getMedia();
        if (!media) {
            return;
        }
        guarded(
            'useVideoJsControls.seek:',
            () => {
                media.currentTime = Math.max(0, targetSec);
            },
            undefined,
        );
    }

    function setPlaybackRate(rate: number): void {
        const media = getMedia();
        if (!media || !Number.isFinite(rate) || rate <= 0) {
            return;
        }
        guarded(
            'useVideoJsControls.setPlaybackRate:',
            () => {
                media.playbackRate = rate;
            },
            undefined,
        );
    }

    function paused(): boolean {
        return guarded('useVideoJsControls.paused:', () => getMedia()?.paused ?? true, true);
    }

    function currentTimeSec(): number {
        return guarded(
            'useVideoJsControls.currentTimeSec:',
            () => {
                const time = Number(getMedia()?.currentTime);
                return Number.isFinite(time) ? time : 0;
            },
            0,
        );
    }

    function playbackRateValue(): number {
        return guarded(
            'useVideoJsControls.playbackRateValue:',
            () => {
                const rate = Number(getMedia()?.playbackRate);
                return Number.isFinite(rate) && rate > 0 ? rate : 1;
            },
            1,
        );
    }

    function getMediaElement(): HTMLVideoElement | null {
        const media = getMedia();
        if (media instanceof HTMLVideoElement) {
            return media;
        }
        // <hlsjs-video> is an autonomous element with an open shadow root
        // wrapping the real <video>; hand that out so callers keep the
        // HTMLVideoElement contract (textTracks, error, instanceof checks).
        return guarded(
            'useVideoJsControls.getMediaElement:',
            () => {
                const inner = media?.shadowRoot?.querySelector('video') ?? null;
                return inner instanceof HTMLVideoElement ? inner : null;
            },
            null,
        );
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

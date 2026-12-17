// Store→provider bridge for the youtube-media adapter: the controller
// the YoutubeMediaElement calls for
// play/pause/seek/volume/mute/rate/quality/caption/cue, plus the
// provider→adapter push (syncMedia) and the room-rate pin. The room sync
// itself (local-* emits, suppressUntil, applyActions) stays in
// YoutubeIframePlayer; this file only translates between the two.
import { type YTPlayer, setCaptionTrack, setQualityLevel } from '../../youtube-api';
import type { YoutubeMediaController, YoutubeMediaElement } from './youtube-media';
import { type YoutubeMediaError, snapshotFromPlayer } from './youtube-media-state';

interface YoutubeMediaBridgeDeps {
    getPlayer: () => YTPlayer | null;
    getVideoId: () => string;
    getPlaybackRate: () => number;
    getMedia: () => YoutubeMediaElement | null;
    getMediaError: () => YoutubeMediaError | null;
    markRemoteAction: () => void;
    clearMediaError: () => void;
    play: () => void;
    pause: () => void;
    commitSeek: (targetSec: number) => void;
}

interface YoutubeMediaBridge {
    controller: YoutubeMediaController;
    /** Push the provider state into the adapter so the skin store converges. */
    syncMedia: () => void;
    /** Cue a video by id, converging the adapter afterwards. */
    cueVideo: (videoId: string) => void;
    /** Pin the room's playback rate on the provider. */
    applyRoomRate: () => void;
}

export function createYoutubeMediaBridge(deps: YoutubeMediaBridgeDeps): YoutubeMediaBridge {
    function syncMedia(): void {
        const media = deps.getMedia();
        if (!media) {
            return;
        }
        const error = deps.getMediaError();
        media.setError(error);
        media.pushSnapshot(snapshotFromPlayer(deps.getPlayer(), deps.getVideoId(), error));
    }

    function applyRoomRate(): void {
        const player = deps.getPlayer();
        const rate = deps.getPlaybackRate();
        if (player && Number.isFinite(rate) && rate > 0) {
            try {
                player.setPlaybackRate(rate);
                syncMedia();
            } catch (error) {
                console.error('youtube-media-bridge.applyRoomRate:', error);
                // Default rate stands; sync actions converge it.
            }
        }
    }

    function cueVideo(videoId: string): void {
        const player = deps.getPlayer();
        if (!player || videoId === '') {
            return;
        }
        deps.markRemoteAction();
        try {
            deps.clearMediaError();
            player.cueVideoById(videoId);
            applyRoomRate();
            syncMedia();
        } catch (error) {
            console.error('youtube-media-bridge.cueVideo:', error);
            // The next snapshot rebuilds the player.
        }
    }

    const controller: YoutubeMediaController = {
        cueVideo: (videoId: string) => cueVideo(videoId),
        pause: () => deps.pause(),
        play: () => deps.play(),
        seek: (seconds: number) => deps.commitSeek(seconds),
        selectCaption: (code: string | null) => {
            if (setCaptionTrack(deps.getPlayer(), code)) {
                syncMedia();
            }
        },
        selectQuality: (id: string | null) => {
            if (setQualityLevel(deps.getPlayer(), id)) {
                syncMedia();
            }
        },
        setMuted: (muted: boolean) => {
            const player = deps.getPlayer();
            if (!player) {
                return;
            }
            try {
                if (player.isMuted() !== muted) {
                    if (muted) {
                        player.mute();
                    } else {
                        player.unMute();
                    }
                }
                syncMedia();
            } catch (error) {
                console.error('youtube-media-bridge.setMuted:', error);
                // Next poll converges.
            }
        },
        setPlaybackRate: (rate: number) => {
            const player = deps.getPlayer();
            if (!player) {
                return;
            }
            try {
                player.setPlaybackRate(rate);
                syncMedia();
            } catch (error) {
                console.error('youtube-media-bridge.setPlaybackRate:', error);
                // Next poll converges.
            }
        },
        setVolume: (value01: number) => {
            const player = deps.getPlayer();
            if (!player) {
                return;
            }
            try {
                player.setVolume(Math.round(value01 * 100));
                if (value01 > 0 && player.isMuted()) {
                    player.unMute();
                }
                syncMedia();
            } catch (error) {
                console.error('youtube-media-bridge.setVolume:', error);
                // Next poll converges.
            }
        },
    };

    return { applyRoomRate, controller, cueVideo, syncMedia };
}

// Store→provider bridge for the youtube-media adapter (SYNC-170
// follow-up): the controller the YoutubeMediaElement calls for
// play/pause/seek/volume/mute/rate/quality/caption/cue, plus the
// provider→adapter push (syncMedia) and the room-rate pin. The room sync
// itself (local-* emits, suppressUntil, applyActions) stays in
// YoutubeIframePlayer; this file only translates between the two.
import { setCaptionTrack, setQualityLevel, type YTPlayer } from '../../../player/youtube-api';
import type { YoutubeMediaController, YoutubeMediaElement } from './youtube-media';
import { snapshotFromPlayer, type YoutubeMediaError } from './youtube-media-state';

export interface YoutubeMediaBridgeDeps {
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

export interface YoutubeMediaBridge {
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
            } catch {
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
        } catch {
            // The next snapshot rebuilds the player.
        }
    }

    const controller: YoutubeMediaController = {
        play: () => deps.play(),
        pause: () => deps.pause(),
        seek: (seconds: number) => deps.commitSeek(seconds),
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
            } catch {
                // Next poll converges.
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
            } catch {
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
            } catch {
                // Next poll converges.
            }
        },
        selectQuality: (id: string | null) => {
            if (setQualityLevel(deps.getPlayer(), id)) {
                syncMedia();
            }
        },
        selectCaption: (code: string | null) => {
            if (setCaptionTrack(deps.getPlayer(), code)) {
                syncMedia();
            }
        },
        cueVideo: (videoId: string) => cueVideo(videoId),
    };

    return { controller, syncMedia, cueVideo, applyRoomRate };
}

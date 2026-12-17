// YouTube IFrame API surface: minimal typings for the parts of
// the official API this app uses (YT.Player constructor with
// videoId/playerVars/events; playVideo, pauseVideo, seekTo, getCurrentTime
// and friends from the IFrame Player API reference), the once-per-page
// script loader for https://www.youtube.com/iframe_api, and small readers
// for the control bar (rates, volume, captions via getOptions/getOption/
// setOption after onApiChange).
import { guarded } from '@bakawatch/shared/utils/guard.ts';

import { YOUTUBE_PLAYER_STATE } from './youtube';

// Subset of YT.Player used by the room player. Names match the official
// IFrame Player API reference exactly.
export interface YTPlayer {
    playVideo: () => void;
    pauseVideo: () => void;
    seekTo: (seconds: number, allowSeekAhead: boolean) => void;
    getCurrentTime: () => number;
    getDuration: () => number;
    getVideoData: () => { title?: string };
    setPlaybackRate: (rate: number) => void;
    getPlaybackRate: () => number;
    getAvailablePlaybackRates: () => number[];
    getAvailableQualityLevels: () => string[];
    getPlaybackQuality: () => string;
    setPlaybackQuality: (quality: string) => void;
    setVolume: (volume: number) => void;
    getVolume: () => number;
    mute: () => void;
    unMute: () => void;
    isMuted: () => boolean;
    getPlayerState: () => number;
    cueVideoById: (videoId: string) => void;
    getOptions: (module?: string) => string[];
    getOption: (module: string, option: string) => unknown;
    setOption: (module: string, option: string, value: unknown) => void;
    destroy: () => void;
}

interface YTNamespace {
    Player: new (
        element: HTMLElement,
        options: {
            videoId: string;
            playerVars: Record<string, number | string>;
            events: Record<string, (event: { data?: unknown; target: YTPlayer }) => void>;
        },
    ) => YTPlayer;
}

declare global {
    interface Window {
        YT?: YTNamespace & { PlayerState?: Record<string, number> };
        onYouTubeIframeAPIReady?: () => void;
    }
}

const IFRAME_API_SRC = 'https://www.youtube.com/iframe_api';
let apiPromise: Promise<YTNamespace> | null = null;

// Load the official IFrame API script once per page (the reference sample
// pattern: script tag + onYouTubeIframeAPIReady). Shared while in flight.
export function loadYouTubeApi(): Promise<YTNamespace> {
    if (window.YT?.Player) {
        return Promise.resolve(window.YT);
    }
    if (apiPromise) {
        return apiPromise;
    }
    apiPromise = new Promise<YTNamespace>((resolve, reject) => {
        const previous = window.onYouTubeIframeAPIReady;
        window.onYouTubeIframeAPIReady = () => {
            previous?.();
            if (window.YT?.Player) {
                resolve(window.YT);
            } else {
                apiPromise = null;
                reject(new Error('youtube api ready without player'));
            }
        };
        const tag = document.createElement('script');
        tag.src = IFRAME_API_SRC;
        tag.async = true;
        tag.addEventListener('error', () => {
            apiPromise = null;
            reject(new Error('youtube api script failed'));
        });
        document.head.appendChild(tag);
    });
    return apiPromise;
}

export function readPlayerState(player: YTPlayer | null): number {
    if (!player) {
        return YOUTUBE_PLAYER_STATE.unstarted;
    }
    return guarded(
        'youtube-api.readPlayerState:',
        () => {
            return player.getPlayerState();
        },
        YOUTUBE_PLAYER_STATE.unstarted,
    );
}

// Finite positive duration in seconds, or null when unknown:
// the sync decision clamps to it and stops replaying ended clips).
export function readDuration(player: YTPlayer | null): number | null {
    return guarded(
        'youtube-api.readDuration:',
        () => {
            const raw = player?.getDuration();
            return typeof raw === 'number' && Number.isFinite(raw) && raw > 0 ? raw : null;
        },
        null,
    );
}

// The video's title as the IFrame API reports it, or null while unknown.
export function readVideoTitle(player: YTPlayer | null): string | null {
    return guarded(
        'youtube-api.readVideoTitle:',
        () => {
            const raw = player?.getVideoData().title;
            return typeof raw === 'string' && raw.trim() !== '' ? raw.trim() : null;
        },
        null,
    );
}

interface PlayerClock {
    timeSec: number;
    rate: number;
}

export function readClock(player: YTPlayer | null): PlayerClock | null {
    if (!player) {
        return null;
    }
    return guarded(
        'youtube-api.readClock:',
        () => {
            const timeSec = player.getCurrentTime();
            const rate = player.getPlaybackRate();
            if (!Number.isFinite(timeSec)) {
                return null;
            }
            return {
                rate: Number.isFinite(rate) && rate > 0 ? rate : 1,
                timeSec: Math.max(0, timeSec),
            };
        },
        null,
    );
}

export function readVolume(player: YTPlayer | null): { volume: number; muted: boolean } | null {
    if (!player) {
        return null;
    }
    return guarded(
        'youtube-api.readVolume:',
        () => {
            const volume = Math.round(player.getVolume());
            return {
                muted: player.isMuted(),
                volume: Math.min(100, Math.max(0, volume)),
            };
        },
        null,
    );
}

interface CaptionTrackInfo {
    code: string;
    name: string;
}

interface CaptionSnapshot {
    tracks: CaptionTrackInfo[];
    selected: string | null;
}

// Caption track list via the captions module (getOptions/getOption, filled
// after the player's onApiChange). Empty when the video has no captions.
function captionTracksFrom(list: unknown): CaptionTrackInfo[] {
    if (!Array.isArray(list)) {
        return [];
    }
    return list
        .filter(
            (track): track is { languageCode: string; languageName?: string } =>
                typeof track === 'object' &&
                track !== null &&
                typeof (track as { languageCode?: unknown }).languageCode === 'string',
        )
        .map((track) => ({
            code: track.languageCode,
            name: track.languageName ?? track.languageCode,
        }));
}

export function readCaptions(player: YTPlayer | null): CaptionSnapshot {
    const empty: CaptionSnapshot = { selected: null, tracks: [] };
    if (!player) {
        return empty;
    }
    return guarded(
        'youtube-api.readCaptions:',
        () => {
            if (!(player.getOptions() ?? []).includes('captions')) {
                return empty;
            }
            const tracks = captionTracksFrom(player.getOption('captions', 'tracklist'));
            const current = player.getOption('captions', 'track') as {
                languageCode?: unknown;
            } | null;
            return {
                selected: typeof current?.languageCode === 'string' ? current.languageCode : null,
                tracks,
            };
        },
        empty,
    );
}

// An empty track object clears the caption track (no cc_load_policy set,
// so captions stay off unless the viewer picks a track).
export function setCaptionTrack(player: YTPlayer | null, code: string | null): boolean {
    if (!player) {
        return false;
    }
    return guarded(
        'youtube-api.setCaptionTrack:',
        () => {
            player.setOption('captions', 'track', code === null ? {} : { languageCode: code });
            return true;
        },
        false,
    );
}

interface QualityLevelInfo {
    id: string;
    label: string;
}

interface QualitySnapshot {
    levels: QualityLevelInfo[];
    selected: string | null;
}

// Playback-quality ids the IFrame API reports, best first. Unknown ids
// sort last and keep their raw id as the label.
const QUALITY_RANK = new Map([
    ['hd2160', 0],
    ['hd1440', 1],
    ['hd1080', 2],
    ['hd720', 3],
    ['large', 4],
    ['medium', 5],
    ['small', 6],
    ['tiny', 7],
]);

// Human label for a YouTube quality id (`hd1080` → `1080p`).
function qualityLabelFor(id: string): string {
    const match = /^hd(?<height>\d+)$/.exec(id);
    if (match) {
        return `${match[1]}p`;
    }
    switch (id) {
        case 'large': {
            return '480p';
        }
        case 'medium': {
            return '360p';
        }
        case 'small': {
            return '240p';
        }
        case 'tiny': {
            return '144p';
        }
        case 'highres': {
            return 'High';
        }
        default: {
            return id;
        }
    }
}

// Sort quality ids best-first; unknown ids keep input order at the end.
function sortQualityIds(ids: string[]): string[] {
    return [...ids].toSorted((a, b) => {
        const rankA = QUALITY_RANK.get(a) ?? QUALITY_RANK.size;
        const rankB = QUALITY_RANK.get(b) ?? QUALITY_RANK.size;
        return rankA - rankB;
    });
}

// Playback quality via the documented quality API
// (getAvailableQualityLevels/getPlaybackQuality/setPlaybackQuality).
// Empty levels when the API offers nothing for the item (audio-only or
// embed restrictions); the caller hides the quality picker then.
export function readQualityLevels(player: YTPlayer | null): QualitySnapshot {
    const empty: QualitySnapshot = { levels: [], selected: null };
    if (!player) {
        return empty;
    }
    return guarded(
        'youtube-api.readQualityLevels:',
        () => {
            const raw = player.getAvailableQualityLevels();
            const levels = (Array.isArray(raw) ? raw : [])
                .filter((id): id is string => typeof id === 'string' && id !== '')
                .filter((id) => id !== 'auto');
            const current = player.getPlaybackQuality();
            return {
                levels: sortQualityIds(levels).map((id) => ({ id, label: qualityLabelFor(id) })),
                selected: typeof current === 'string' && current !== '' ? current : null,
            };
        },
        empty,
    );
}

// Pin a quality level, or `null` for automatic (`default` lets YouTube's
// ABR choose; the API has no callable `auto` value). Local only: YouTube
// items carry no server stream choices, so no preference is sent.
export function setQualityLevel(player: YTPlayer | null, id: string | null): boolean {
    if (!player) {
        return false;
    }
    return guarded(
        'youtube-api.setQualityLevel:',
        () => {
            player.setPlaybackQuality(id === null ? 'default' : id);
            return true;
        },
        false,
    );
}

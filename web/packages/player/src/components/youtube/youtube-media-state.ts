// Pure YouTube→media-snapshot mapping for the <youtube-media> adapter
// Reads the YT.Player through the existing readers in
// player/youtube-api and produces the store-facing snapshot plus the DOM
// events the media element must dispatch on each transition. No DOM here so
// the mapping stays unit-testable in the node test env.

import { YOUTUBE_PLAYER_STATE } from '../../youtube';
import {
    type YTPlayer,
    readCaptions,
    readClock,
    readDuration,
    readPlayerState,
    readQualityLevels,
    readVolume,
} from '../../youtube-api';

type YoutubePlayer = YTPlayer | null;

// The IFrame API only accepts this range (the playback-rate docs call it
// out: YouTube plays 0.25 through 2). The store intersects its default
// rates with media.playbackRateRange, so reporting this range keeps the
// speed menu to rates the provider honours.
export const YOUTUBE_RATE_RANGE = { max: 2, min: 0.25 } as const;

export interface YoutubeQualitySnapshot {
    id: string;
    label: string;
    height: number | null;
}

export interface YoutubeCaptionSnapshot {
    code: string;
    name: string;
}

export interface YoutubeMediaError {
    code: number;
    message: string;
}

export interface YoutubeMediaSnapshot {
    videoId: string;
    paused: boolean;
    ended: boolean;
    buffering: boolean;
    currentTime: number;
    /** NaN while unknown (the store resolves it to 0). */
    duration: number;
    /** 0 to 1. */
    volume: number;
    muted: boolean;
    playbackRate: number;
    /** HTMLMediaElement HAVE_* value. */
    readyState: number;
    error: YoutubeMediaError | null;
    qualityLevels: YoutubeQualitySnapshot[];
    /** Reported playback quality, or null for automatic. */
    qualitySelected: string | null;
    captionTracks: YoutubeCaptionSnapshot[];
    captionSelected: string | null;
}

export function defaultYoutubeMediaSnapshot(videoId: string): YoutubeMediaSnapshot {
    return {
        buffering: false,
        captionSelected: null,
        captionTracks: [],
        currentTime: 0,
        duration: NaN,
        ended: false,
        error: null,
        muted: false,
        paused: true,
        playbackRate: 1,
        qualityLevels: [],
        qualitySelected: null,
        readyState: 0,
        videoId,
        volume: 1,
    };
}

// Height for a YouTube quality id, for rendition dimensions and the skin's
// `{height}p` labels. Null for ids with no pixel meaning (`highres`).
const QUALITY_HEIGHTS: Record<string, number> = {
    hd1080: 1080,
    hd1440: 1440,
    hd2160: 2160,
    hd720: 720,
    large: 480,
    medium: 360,
    small: 240,
    tiny: 144,
};

export function qualityHeightFor(id: string): number | null {
    return QUALITY_HEIGHTS[id] ?? null;
}

function mapReadyState(state: number, duration: number): number {
    const known = Number.isFinite(duration) && duration > 0;
    if (state === YOUTUBE_PLAYER_STATE.buffering) {
        // Below HAVE_FUTURE_DATA so the playback feature reports waiting
        // while the provider stalls (mirrors native buffering).
        return 2;
    }
    if (
        state === YOUTUBE_PLAYER_STATE.playing ||
        state === YOUTUBE_PLAYER_STATE.paused ||
        state === YOUTUBE_PLAYER_STATE.ended
    ) {
        return known ? 4 : 1;
    }
    if (state === YOUTUBE_PLAYER_STATE.cued) {
        return known ? 1 : 0;
    }
    return 0;
}

// Snapshot of the provider for the media element. Buffering counts as
// playing (not paused): native media stays unpaused while it stalls, which
// is what the waiting indicator keys off.
export function snapshotFromPlayer(
    player: YoutubePlayer,
    videoId: string,
    error: YoutubeMediaError | null = null,
): YoutubeMediaSnapshot {
    const state = readPlayerState(player);
    const clock = readClock(player);
    const volume = readVolume(player);
    const duration = readDuration(player);
    const quality = readQualityLevels(player);
    const captions = readCaptions(player);
    const playing =
        state === YOUTUBE_PLAYER_STATE.playing || state === YOUTUBE_PLAYER_STATE.buffering;
    const timeSec = clock?.timeSec ?? 0;
    return {
        buffering: state === YOUTUBE_PLAYER_STATE.buffering,
        captionSelected: captions.selected,
        captionTracks: captions.tracks.map((track) => ({ code: track.code, name: track.name })),
        currentTime: timeSec,
        duration: duration ?? NaN,
        ended: state === YOUTUBE_PLAYER_STATE.ended,
        error,
        muted: volume?.muted ?? false,
        paused: !playing,
        playbackRate: clock?.rate ?? 1,
        qualityLevels: quality.levels.map((level) => ({
            height: qualityHeightFor(level.id),
            id: level.id,
            label: level.label,
        })),
        qualitySelected: quality.selected,
        readyState: mapReadyState(state, duration ?? NaN),
        videoId,
        volume: volume ? volume.volume / 100 : 1,
    };
}

// Clamp a rate into the provider range (the store clamps again and warns;
// clamping here keeps the media getter truthful).
export function clampPlaybackRate(rate: number): number {
    if (!Number.isFinite(rate) || rate <= 0) {
        return 1;
    }
    const clamped = Math.min(YOUTUBE_RATE_RANGE.max, Math.max(YOUTUBE_RATE_RANGE.min, rate));
    return Math.round(clamped * 1e5) / 1e5;
}

type YoutubeMediaEvent =
    | 'play'
    | 'playing'
    | 'pause'
    | 'ended'
    | 'seeking'
    | 'seeked'
    | 'timeupdate'
    | 'durationchange'
    | 'loadedmetadata'
    | 'volumechange'
    | 'ratechange'
    | 'waiting'
    | 'canplay'
    | 'loadstart'
    | 'emptied'
    | 'error'
    | 'progress';

function isFiniteDuration(value: number): boolean {
    return Number.isFinite(value) && value > 0;
}

function sameDuration(a: number, b: number): boolean {
    if (Number.isNaN(a) && Number.isNaN(b)) {
        return true;
    }
    return a === b;
}

function pushErrorEvent(
    prev: YoutubeMediaSnapshot,
    next: YoutubeMediaSnapshot,
    events: YoutubeMediaEvent[],
): void {
    if (prev.error === null && next.error !== null) {
        events.push('error');
    }
}

function pushMetadataEvents(
    prev: YoutubeMediaSnapshot,
    next: YoutubeMediaSnapshot,
    events: YoutubeMediaEvent[],
): void {
    const hadMetadata = isFiniteDuration(prev.duration);
    const hasMetadata = isFiniteDuration(next.duration);
    if (!hadMetadata && hasMetadata) {
        events.push('loadedmetadata', 'durationchange');
    } else if (!sameDuration(prev.duration, next.duration)) {
        events.push('durationchange');
    }
}

function pushTransportEvents(
    prev: YoutubeMediaSnapshot,
    next: YoutubeMediaSnapshot,
    events: YoutubeMediaEvent[],
): void {
    if (prev.paused && !next.paused) {
        events.push('play');
    } else if (!prev.paused && next.paused) {
        events.push('pause');
    }
    if (!prev.ended && next.ended) {
        events.push('ended');
    }
    if (!prev.buffering && next.buffering) {
        events.push('waiting');
    }
}

function pushPlayingEvent(
    prev: YoutubeMediaSnapshot,
    next: YoutubeMediaSnapshot,
    events: YoutubeMediaEvent[],
): void {
    const wasPlaying = !prev.paused && !prev.buffering && !prev.ended;
    const isPlaying = !next.paused && !next.buffering && !next.ended;
    if (!wasPlaying && isPlaying) {
        events.push('playing');
    }
}

function pushStateEvents(
    prev: YoutubeMediaSnapshot,
    next: YoutubeMediaSnapshot,
    events: YoutubeMediaEvent[],
): void {
    if (prev.readyState < 3 && next.readyState >= 3) {
        events.push('canplay');
    }
    if (prev.volume !== next.volume || prev.muted !== next.muted) {
        events.push('volumechange');
    }
    if (prev.playbackRate !== next.playbackRate) {
        events.push('ratechange');
    }
    if (prev.currentTime !== next.currentTime) {
        events.push('timeupdate');
    }
}

// DOM events for a snapshot transition, in dispatch order. A video change
// resets the pipeline (loadstart/emptied only); the fresh metadata arrives
// with the next snapshot. Quality and caption list changes are delivered
// through their own list events, not here.
export function diffMediaEvents(
    prev: YoutubeMediaSnapshot,
    next: YoutubeMediaSnapshot,
): YoutubeMediaEvent[] {
    if (prev.videoId !== next.videoId) {
        return ['loadstart', 'emptied'];
    }
    const events: YoutubeMediaEvent[] = [];
    pushErrorEvent(prev, next, events);
    pushMetadataEvents(prev, next, events);
    pushTransportEvents(prev, next, events);
    pushPlayingEvent(prev, next, events);
    pushStateEvents(prev, next, events);
    return events;
}

// A store seek settles on the next provider poll: the playhead is close
// enough to the target, or the provider never got there (timeout so the
// store's seek() promise cannot hang).
export function shouldSettleSeek(
    targetSec: number,
    currentSec: number,
    startedAtMs: number,
    nowMs: number,
): boolean {
    if (Math.abs(currentSec - targetSec) <= 0.75) {
        return true;
    }
    return nowMs - startedAtMs >= 2000;
}

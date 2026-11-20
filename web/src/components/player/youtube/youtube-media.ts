// <youtube-media>: store-facing media facade over the YouTube IFrame
// player (SYNC-170 follow-up). YoutubeIframePlayer owns the YT.Player and
// all room sync; this element mirrors provider state into the media surface
// the video-player store reads (currentTime, duration, paused, volume,
// muted, playbackRate, readyState, error, videoRenditions, textTracks) and
// forwards store writes through YoutubeMediaController. Events follow the
// diff in youtube-media-state so the skin sees a native-like element.
import { MediaAttachMixin } from '@videojs/html';
import { YoutubeCaptionTrackList, YoutubeVideoRenditionList } from './youtube-media-lists';
import {
    clampPlaybackRate,
    defaultYoutubeMediaSnapshot,
    diffMediaEvents,
    shouldSettleSeek,
    YOUTUBE_RATE_RANGE,
    type YoutubeMediaError,
    type YoutubeMediaSnapshot,
} from './youtube-media-state';

export interface YoutubeMediaController {
    play(): void;
    pause(): void;
    seek(seconds: number): void;
    setVolume(value01: number): void;
    setMuted(muted: boolean): void;
    setPlaybackRate(rate: number): void;
    selectQuality(id: string | null): void;
    selectCaption(code: string | null): void;
    cueVideo(videoId: string): void;
}

function watchUrlFor(videoId: string): string {
    return videoId !== '' ? `https://www.youtube.com/watch?v=${videoId}` : '';
}

function videoIdFromSrc(src: string): string | null {
    const trimmed = src.trim();
    if (trimmed === '') {
        return null;
    }
    try {
        const url = new URL(trimmed, window.location.href);
        if (url.hostname === 'youtu.be') {
            const id = url.pathname.split('/').filter(Boolean)[0] ?? '';
            return id !== '' ? id : null;
        }
        const param = url.searchParams.get('v');
        if (param !== null && param !== '') {
            return param;
        }
    } catch {
        // Not a URL; fall through to the bare-id check.
    }
    return /^[A-Za-z0-9_-]{6,}$/.test(trimmed) ? trimmed : null;
}

export class YoutubeMediaElement extends MediaAttachMixin(HTMLElement) {
    controller: YoutubeMediaController | null = null;
    readonly videoRenditions: YoutubeVideoRenditionList;
    readonly textTracks: YoutubeCaptionTrackList;

    private _videoId = '';
    private _paused = true;
    private _ended = false;
    private _buffering = false;
    private _currentTime = 0;
    private _duration = NaN;
    private _volume = 1;
    private _muted = false;
    private _defaultMuted = false;
    private _playbackRate = 1;
    private _defaultPlaybackRate = 1;
    private _readyState = 0;
    private _error: YoutubeMediaError | null = null;
    private _seekTarget: number | null = null;
    private _seekStartedAt = 0;

    constructor() {
        super();
        this.videoRenditions = new YoutubeVideoRenditionList((id) =>
            this.controller?.selectQuality(id),
        );
        this.textTracks = new YoutubeCaptionTrackList((code) =>
            this.controller?.selectCaption(code),
        );
    }

    getMediaTarget(): this {
        return this;
    }

    // -- source -----------------------------------------------------------
    get videoId(): string {
        return this._videoId;
    }

    set videoId(next: string) {
        if (next === this._videoId) {
            return;
        }
        const volume = this._volume;
        const muted = this._muted;
        const playbackRate = this._playbackRate;
        this._seekTarget = null;
        this.pushSnapshot({
            ...defaultYoutubeMediaSnapshot(next),
            volume,
            muted,
            playbackRate,
        });
        this.controller?.cueVideo(next);
    }

    get src(): string {
        return watchUrlFor(this._videoId);
    }

    set src(next: string) {
        const id = videoIdFromSrc(next);
        if (id !== null) {
            this.videoId = id;
        }
    }

    get currentSrc(): string {
        return this.src;
    }

    get readyState(): number {
        return this._readyState;
    }

    load(): void {}

    canPlayType(): string {
        return '';
    }

    // -- playback ---------------------------------------------------------
    get paused(): boolean {
        return this._paused;
    }

    get ended(): boolean {
        return this._ended;
    }

    get seeking(): boolean {
        return this._seekTarget !== null;
    }

    async play(): Promise<void> {
        this._paused = false;
        this._ended = false;
        this.dispatchEvent(new Event('play'));
        try {
            this.controller?.play();
        } catch {
            // Provider mid-rebuild; the next room:control tick retries.
        }
    }

    pause(): void {
        this._paused = true;
        this.dispatchEvent(new Event('pause'));
        try {
            this.controller?.pause();
        } catch {
            // Provider mid-rebuild; the next room:control tick retries.
        }
    }

    // -- time -------------------------------------------------------------
    get currentTime(): number {
        return this._currentTime;
    }

    set currentTime(next: number) {
        const target = Math.max(0, next);
        this._seekTarget = target;
        this._seekStartedAt = Date.now();
        this.dispatchEvent(new Event('seeking'));
        try {
            this.controller?.seek(target);
        } catch {
            // Provider mid-rebuild; the settle timeout releases the store.
        }
    }

    get duration(): number {
        return this._duration;
    }

    // -- volume -----------------------------------------------------------
    get volume(): number {
        return this._volume;
    }

    set volume(next: number) {
        const clamped = Math.min(1, Math.max(0, next));
        this._volume = clamped;
        this.dispatchEvent(new Event('volumechange'));
        try {
            this.controller?.setVolume(clamped);
        } catch {
            // Next poll converges.
        }
    }

    get muted(): boolean {
        return this._muted;
    }

    set muted(next: boolean) {
        this._muted = next;
        this.dispatchEvent(new Event('volumechange'));
        try {
            this.controller?.setMuted(next);
        } catch {
            // Next poll converges.
        }
    }

    get defaultMuted(): boolean {
        return this._defaultMuted;
    }

    set defaultMuted(next: boolean) {
        this._defaultMuted = next;
    }

    // -- rate -------------------------------------------------------------
    get playbackRate(): number {
        return this._playbackRate;
    }

    set playbackRate(next: number) {
        const clamped = clampPlaybackRate(next);
        this._playbackRate = clamped;
        this.dispatchEvent(new Event('ratechange'));
        try {
            this.controller?.setPlaybackRate(clamped);
        } catch {
            // Next poll converges.
        }
    }

    get defaultPlaybackRate(): number {
        return this._defaultPlaybackRate;
    }

    set defaultPlaybackRate(next: number) {
        this._defaultPlaybackRate = next;
    }

    get playbackRateRange(): { min: number; max: number } {
        return { ...YOUTUBE_RATE_RANGE };
    }

    // -- buffer/opt-outs --------------------------------------------------
    get buffered(): undefined {
        return undefined;
    }

    get seekable(): undefined {
        return undefined;
    }

    // -- error ------------------------------------------------------------
    get error(): YoutubeMediaError | null {
        return this._error;
    }

    setError(error: YoutubeMediaError | null): void {
        const changed =
            (this._error === null) !== (error === null) ||
            this._error?.code !== error?.code ||
            this._error?.message !== error?.message;
        if (!changed) {
            return;
        }
        this._error = error;
        if (error !== null) {
            this.dispatchEvent(new Event('error'));
        }
    }

    // -- dimensions -------------------------------------------------------
    get videoWidth(): number {
        const active = [...this.videoRenditions].find((item) => item.active);
        return active?.width ?? 0;
    }

    get videoHeight(): number {
        const active = [...this.videoRenditions].find((item) => item.active);
        return active?.height ?? 0;
    }

    // -- provider push ----------------------------------------------------
    pushSnapshot(next: YoutubeMediaSnapshot): void {
        const prev = this.currentSnapshot();
        const events = diffMediaEvents(prev, next);
        this._videoId = next.videoId;
        this._paused = next.paused;
        this._ended = next.ended;
        this._buffering = next.buffering;
        this._currentTime = next.currentTime;
        this._duration = next.duration;
        this._volume = next.volume;
        this._muted = next.muted;
        this._playbackRate = next.playbackRate;
        this._readyState = next.readyState;
        if (
            (this._error === null) !== (next.error === null) ||
            this._error?.code !== next.error?.code
        ) {
            this._error = next.error;
        }
        this.videoRenditions.replace(next.qualityLevels, next.qualitySelected);
        this.textTracks.replace(next.captionTracks, next.captionSelected);
        for (const type of events) {
            this.dispatchEvent(new Event(type));
        }
        if (
            this._seekTarget !== null &&
            shouldSettleSeek(this._seekTarget, this._currentTime, this._seekStartedAt, Date.now())
        ) {
            this._seekTarget = null;
            this.dispatchEvent(new Event('seeked'));
        }
    }

    private currentSnapshot(): YoutubeMediaSnapshot {
        return {
            videoId: this._videoId,
            paused: this._paused,
            ended: this._ended,
            buffering: this._buffering,
            currentTime: this._currentTime,
            duration: this._duration,
            volume: this._volume,
            muted: this._muted,
            playbackRate: this._playbackRate,
            readyState: this._readyState,
            error: this._error,
            qualityLevels: [],
            qualitySelected: null,
            captionTracks: [],
            captionSelected: null,
        };
    }
}

if (typeof customElements !== 'undefined' && !customElements.get('youtube-media')) {
    customElements.define('youtube-media', YoutubeMediaElement);
}

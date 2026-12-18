// <youtube-media>: store-facing media facade over the YouTube IFrame
// player. YoutubeIframePlayer owns the YT.Player and
// all room sync; this element mirrors provider state into the media surface
// the video-player store reads (currentTime, duration, paused, volume,
// muted, playbackRate, readyState, error, videoRenditions, textTracks) and
// forwards store writes through YoutubeMediaController. Events follow the
// diff in youtube-media-state so the skin sees a native-like element.
import { guarded } from '@bakawatch/shared/utils/guard.ts';
import { MediaAttachMixin as mediaAttachMixin } from '@videojs/html';

import { YoutubeCaptionTrackList, YoutubeVideoRenditionList } from './youtube-media-lists';
import {
    YOUTUBE_RATE_RANGE,
    type YoutubeMediaError,
    type YoutubeMediaSnapshot,
    clampPlaybackRate,
    defaultYoutubeMediaSnapshot,
    diffMediaEvents,
    shouldSettleSeek,
} from './youtube-media-state';

export interface YoutubeMediaController {
    play: () => void;
    pause: () => void;
    seek: (seconds: number) => void;
    setVolume: (value01: number) => void;
    setMuted: (muted: boolean) => void;
    setPlaybackRate: (rate: number) => void;
    selectQuality: (id: string | null) => void;
    selectCaption: (code: string | null) => void;
    cueVideo: (videoId: string) => void;
}

function watchUrlFor(videoId: string): string {
    return videoId !== '' ? `https://www.youtube.com/watch?v=${videoId}` : '';
}

function idFromYoutuBeUrl(url: URL): string | null {
    const id = url.pathname.split('/').find(Boolean) ?? '';
    return id !== '' ? id : null;
}

// Not a URL: the error is logged and the bare-id check decides.
function idFromUrl(trimmed: string): string | null {
    return guarded(
        'youtube-media.idFromUrl:',
        () => {
            const url = new URL(trimmed, window.location.href);
            if (url.hostname === 'youtu.be') {
                return idFromYoutuBeUrl(url);
            }
            const param = url.searchParams.get('v');
            return param !== null && param !== '' ? param : null;
        },
        null,
    );
}

function videoIdFromSrc(src: string): string | null {
    const trimmed = src.trim();
    if (trimmed === '') {
        return null;
    }
    const fromUrl = idFromUrl(trimmed);
    if (fromUrl !== null) {
        return fromUrl;
    }
    return /^[A-Za-z0-9_-]{6,}$/.test(trimmed) ? trimmed : null;
}

export class YoutubeMediaElement extends mediaAttachMixin(HTMLElement) {
    controller: YoutubeMediaController | null = null;
    readonly videoRenditions: YoutubeVideoRenditionList;
    readonly textTracks: YoutubeCaptionTrackList;

    private videoIdValue = '';
    private pausedValue = true;
    private endedValue = false;
    private bufferingValue = false;
    private currentTimeValue = 0;
    private durationValue = NaN;
    private volumeValue = 1;
    private mutedValue = false;
    private defaultMutedValue = false;
    private playbackRateValue = 1;
    private defaultPlaybackRateValue = 1;
    private readyStateValue = 0;
    private errorValue: YoutubeMediaError | null = null;
    private seekTargetValue: number | null = null;
    private seekStartedAtValue = 0;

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
        return this.videoIdValue;
    }

    set videoId(next: string) {
        if (next === this.videoIdValue) {
            return;
        }
        const volume = this.volumeValue;
        const muted = this.mutedValue;
        const playbackRate = this.playbackRateValue;
        this.seekTargetValue = null;
        this.pushSnapshot({
            ...defaultYoutubeMediaSnapshot(next),
            muted,
            playbackRate,
            volume,
        });
        this.controller?.cueVideo(next);
    }

    get src(): string {
        return watchUrlFor(this.videoIdValue);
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
        return this.readyStateValue;
    }

    load(): void {}

    canPlayType(): string {
        return '';
    }

    // -- playback ---------------------------------------------------------
    get paused(): boolean {
        return this.pausedValue;
    }

    get ended(): boolean {
        return this.endedValue;
    }

    get seeking(): boolean {
        return this.seekTargetValue !== null;
    }

    async play(): Promise<void> {
        this.pausedValue = false;
        this.endedValue = false;
        this.dispatchEvent(new Event('play'));
        // Provider mid-rebuild; the next room:control tick retries.
        guarded(
            'youtube-media.play:',
            () => {
                this.controller?.play();
            },
            undefined,
        );
    }

    pause(): void {
        this.pausedValue = true;
        this.dispatchEvent(new Event('pause'));
        // Provider mid-rebuild; the next room:control tick retries.
        guarded(
            'youtube-media.pause:',
            () => {
                this.controller?.pause();
            },
            undefined,
        );
    }

    // -- time -------------------------------------------------------------
    get currentTime(): number {
        return this.currentTimeValue;
    }

    set currentTime(next: number) {
        const target = Math.max(0, next);
        this.seekTargetValue = target;
        this.seekStartedAtValue = Date.now();
        this.dispatchEvent(new Event('seeking'));
        // Provider mid-rebuild; the settle timeout releases the store.
        guarded(
            'youtube-media.currentTime:',
            () => {
                this.controller?.seek(target);
            },
            undefined,
        );
    }

    get duration(): number {
        return this.durationValue;
    }

    // -- volume -----------------------------------------------------------
    get volume(): number {
        return this.volumeValue;
    }

    set volume(next: number) {
        const clamped = Math.min(1, Math.max(0, next));
        this.volumeValue = clamped;
        this.dispatchEvent(new Event('volumechange'));
        // Next poll converges.
        guarded(
            'youtube-media.volume:',
            () => {
                this.controller?.setVolume(clamped);
            },
            undefined,
        );
    }

    get muted(): boolean {
        return this.mutedValue;
    }

    set muted(next: boolean) {
        this.mutedValue = next;
        this.dispatchEvent(new Event('volumechange'));
        // Next poll converges.
        guarded(
            'youtube-media.muted:',
            () => {
                this.controller?.setMuted(next);
            },
            undefined,
        );
    }

    get defaultMuted(): boolean {
        return this.defaultMutedValue;
    }

    set defaultMuted(next: boolean) {
        this.defaultMutedValue = next;
    }

    // -- rate -------------------------------------------------------------
    get playbackRate(): number {
        return this.playbackRateValue;
    }

    set playbackRate(next: number) {
        const clamped = clampPlaybackRate(next);
        this.playbackRateValue = clamped;
        this.dispatchEvent(new Event('ratechange'));
        // Next poll converges.
        guarded(
            'youtube-media.playbackRate:',
            () => {
                this.controller?.setPlaybackRate(clamped);
            },
            undefined,
        );
    }

    get defaultPlaybackRate(): number {
        return this.defaultPlaybackRateValue;
    }

    set defaultPlaybackRate(next: number) {
        this.defaultPlaybackRateValue = next;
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
        return this.errorValue;
    }

    setError(error: YoutubeMediaError | null): void {
        const changed =
            (this.errorValue === null) !== (error === null) ||
            this.errorValue?.code !== error?.code ||
            this.errorValue?.message !== error?.message;
        if (!changed) {
            return;
        }
        this.errorValue = error;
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
        const events = diffMediaEvents(this.currentSnapshot(), next);
        this.applySnapshotFields(next);
        this.syncSnapshotError(next.error);
        this.videoRenditions.replace(next.qualityLevels, next.qualitySelected);
        this.textTracks.replace(next.captionTracks, next.captionSelected);
        for (const type of events) {
            this.dispatchEvent(new Event(type));
        }
        this.settleSeek();
    }

    private applySnapshotFields(next: YoutubeMediaSnapshot): void {
        this.videoIdValue = next.videoId;
        this.pausedValue = next.paused;
        this.endedValue = next.ended;
        this.bufferingValue = next.buffering;
        this.currentTimeValue = next.currentTime;
        this.durationValue = next.duration;
        this.volumeValue = next.volume;
        this.mutedValue = next.muted;
        this.playbackRateValue = next.playbackRate;
        this.readyStateValue = next.readyState;
    }

    private syncSnapshotError(next: YoutubeMediaError | null): void {
        if (
            (this.errorValue === null) !== (next === null) ||
            this.errorValue?.code !== next?.code
        ) {
            this.errorValue = next;
        }
    }

    private settleSeek(): void {
        if (
            this.seekTargetValue !== null &&
            shouldSettleSeek(
                this.seekTargetValue,
                this.currentTimeValue,
                this.seekStartedAtValue,
                Date.now(),
            )
        ) {
            this.seekTargetValue = null;
            this.dispatchEvent(new Event('seeked'));
        }
    }

    private currentSnapshot(): YoutubeMediaSnapshot {
        return {
            buffering: this.bufferingValue,
            captionSelected: null,
            captionTracks: [],
            currentTime: this.currentTimeValue,
            duration: this.durationValue,
            ended: this.endedValue,
            error: this.errorValue,
            muted: this.mutedValue,
            paused: this.pausedValue,
            playbackRate: this.playbackRateValue,
            qualityLevels: [],
            qualitySelected: null,
            readyState: this.readyStateValue,
            videoId: this.videoIdValue,
            volume: this.volumeValue,
        };
    }
}

if (typeof customElements !== 'undefined' && !customElements.get('youtube-media')) {
    customElements.define('youtube-media', YoutubeMediaElement);
}

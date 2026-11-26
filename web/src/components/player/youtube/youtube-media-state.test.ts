// Unit tests for the <youtube-media> state mapping: snapshot reads, event
// diffs, rate clamping and seek settling, all against a fake YT.Player.
import { describe, expect, it, vi } from 'vitest';
import { YOUTUBE_PLAYER_STATE } from '../../../player/youtube';
import type { YTPlayer } from '../../../player/youtube-api';
import {
    availableRateOptions,
    clampPlaybackRate,
    defaultYoutubeMediaSnapshot,
    diffMediaEvents,
    qualityHeightFor,
    shouldSettleSeek,
    snapshotFromPlayer,
    type YoutubeMediaSnapshot,
} from './youtube-media-state';

function fakePlayer(overrides: Partial<YTPlayer> = {}): YTPlayer {
    return {
        playVideo: vi.fn(),
        pauseVideo: vi.fn(),
        seekTo: vi.fn(),
        getCurrentTime: () => 12.5,
        getDuration: () => 120,
        getVideoData: () => ({}),
        setPlaybackRate: vi.fn(),
        getPlaybackRate: () => 1,
        getAvailablePlaybackRates: () => [1],
        getAvailableQualityLevels: () => ['hd1080', 'hd720', 'large', 'medium'],
        getPlaybackQuality: () => 'hd720',
        setPlaybackQuality: vi.fn(),
        setVolume: vi.fn(),
        getVolume: () => 80,
        mute: vi.fn(),
        unMute: vi.fn(),
        isMuted: () => false,
        getPlayerState: () => YOUTUBE_PLAYER_STATE.playing,
        cueVideoById: vi.fn(),
        getOptions: () => [],
        getOption: () => null,
        setOption: vi.fn(),
        destroy: vi.fn(),
        ...overrides,
    };
}

function snapshot(overrides: Partial<YoutubeMediaSnapshot> = {}): YoutubeMediaSnapshot {
    return { ...defaultYoutubeMediaSnapshot('vid'), ...overrides };
}

describe('snapshotFromPlayer', () => {
    it('maps a playing provider to unpaused media with metadata', () => {
        const next = snapshotFromPlayer(fakePlayer(), 'vid', null);
        expect(next.paused).toBe(false);
        expect(next.ended).toBe(false);
        expect(next.buffering).toBe(false);
        expect(next.currentTime).toBe(12.5);
        expect(next.duration).toBe(120);
        expect(next.volume).toBeCloseTo(0.8);
        expect(next.muted).toBe(false);
        expect(next.playbackRate).toBe(1);
        expect(next.readyState).toBe(4);
        expect(next.error).toBeNull();
    });

    it('treats buffering as playing so the waiting indicator can engage', () => {
        const next = snapshotFromPlayer(
            fakePlayer({ getPlayerState: () => YOUTUBE_PLAYER_STATE.buffering }),
            'vid',
        );
        expect(next.paused).toBe(false);
        expect(next.buffering).toBe(true);
        expect(next.readyState).toBeLessThan(3);
    });

    it('maps ended to paused plus ended', () => {
        const next = snapshotFromPlayer(
            fakePlayer({ getPlayerState: () => YOUTUBE_PLAYER_STATE.ended }),
            'vid',
        );
        expect(next.paused).toBe(true);
        expect(next.ended).toBe(true);
    });

    it('reports NaN duration and readyState 0 before the provider loads', () => {
        const next = snapshotFromPlayer(
            fakePlayer({
                getPlayerState: () => YOUTUBE_PLAYER_STATE.unstarted,
                getDuration: () => 0,
            }),
            'vid',
        );
        expect(next.duration).toBeNaN();
        expect(next.readyState).toBe(0);
        expect(next.paused).toBe(true);
    });

    it('maps quality levels with heights and the selected id', () => {
        const next = snapshotFromPlayer(fakePlayer(), 'vid');
        expect(next.qualityLevels.map((level) => level.id)).toEqual([
            'hd1080',
            'hd720',
            'large',
            'medium',
        ]);
        expect(next.qualityLevels[0]).toEqual({ id: 'hd1080', label: '1080p', height: 1080 });
        expect(next.qualitySelected).toBe('hd720');
    });

    it('maps caption tracks and the selected language', () => {
        const player = fakePlayer({
            getOptions: () => ['captions'],
            getOption: (module: string, option: string) => {
                if (module === 'captions' && option === 'tracklist') {
                    return [{ languageCode: 'en', languageName: 'English' }];
                }
                if (module === 'captions' && option === 'track') {
                    return { languageCode: 'en' };
                }
                return null;
            },
        });
        const next = snapshotFromPlayer(player, 'vid');
        expect(next.captionTracks).toEqual([{ code: 'en', name: 'English' }]);
        expect(next.captionSelected).toBe('en');
    });

    it('reads a null player as unstarted without throwing', () => {
        const next = snapshotFromPlayer(null, 'vid');
        expect(next.paused).toBe(true);
        expect(next.duration).toBeNaN();
        expect(next.qualityLevels).toEqual([]);
    });
});

describe('diffMediaEvents', () => {
    it('resets the pipeline on a video change', () => {
        const prev = snapshot({ videoId: 'a', currentTime: 5 });
        const next = snapshot({ videoId: 'b', currentTime: 0 });
        expect(diffMediaEvents(prev, next)).toEqual(['loadstart', 'emptied']);
    });

    it('announces first metadata with loadedmetadata plus durationchange', () => {
        const prev = snapshot({ duration: NaN, readyState: 0 });
        const next = snapshot({ duration: 120, readyState: 4 });
        expect(diffMediaEvents(prev, next)).toEqual(
            expect.arrayContaining(['loadedmetadata', 'durationchange', 'canplay']),
        );
    });

    it('fires play and playing on a pause-to-play transition', () => {
        const prev = snapshot({ paused: true });
        const next = snapshot({ paused: false, currentTime: 1 });
        expect(diffMediaEvents(prev, next)).toEqual(
            expect.arrayContaining(['play', 'playing', 'timeupdate']),
        );
    });

    it('fires waiting when the provider starts buffering', () => {
        const prev = snapshot({ paused: false, buffering: false, currentTime: 9 });
        const next = snapshot({ paused: false, buffering: true, currentTime: 9 });
        expect(diffMediaEvents(prev, next)).toEqual(['waiting']);
    });

    it('fires pause and ended when the clip finishes', () => {
        const prev = snapshot({ paused: false, ended: false, currentTime: 119 });
        const next = snapshot({ paused: true, ended: true, currentTime: 120 });
        const events = diffMediaEvents(prev, next);
        expect(events).toEqual(expect.arrayContaining(['pause', 'ended', 'timeupdate']));
    });

    it('fires volumechange and ratechange on their transitions', () => {
        const prev = snapshot({});
        const next = snapshot({ volume: 0.5, muted: true, playbackRate: 1.5 });
        expect(diffMediaEvents(prev, next)).toEqual(['volumechange', 'ratechange']);
    });

    it('stays silent when nothing changed', () => {
        expect(diffMediaEvents(snapshot({}), snapshot({}))).toEqual([]);
    });
});

describe('clampPlaybackRate', () => {
    it('clamps to the provider range and drops non-positive input', () => {
        expect(clampPlaybackRate(1.5)).toBe(1.5);
        expect(clampPlaybackRate(4)).toBe(2);
        expect(clampPlaybackRate(0.1)).toBe(0.25);
        expect(clampPlaybackRate(0)).toBe(1);
        expect(clampPlaybackRate(Number.NaN)).toBe(1);
    });
});

describe('qualityHeightFor', () => {
    it('maps ids to heights and unknown ids to null', () => {
        expect(qualityHeightFor('hd1080')).toBe(1080);
        expect(qualityHeightFor('tiny')).toBe(144);
        expect(qualityHeightFor('highres')).toBeNull();
        expect(qualityHeightFor('auto')).toBeNull();
    });
});

describe('shouldSettleSeek', () => {
    it('settles near the target or on timeout', () => {
        expect(shouldSettleSeek(10, 10.4, 0, 500)).toBe(true);
        expect(shouldSettleSeek(10, 5, 0, 500)).toBe(false);
        expect(shouldSettleSeek(10, 5, 0, 2000)).toBe(true);
    });
});

describe('availableRateOptions', () => {
    it('narrows reported rates to the provider range, sorted', () => {
        const player = fakePlayer({
            getAvailablePlaybackRates: () => [2, 0.25, 1.5, 1, 4, 0.1],
        });
        expect(availableRateOptions(player)).toEqual([0.25, 1, 1.5, 2]);
    });
});

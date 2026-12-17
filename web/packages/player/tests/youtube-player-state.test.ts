// What the YouTube iframe player reports: the drift-correction state and the presence snapshot,
// both null until the clock can be read, plus the error text and the player options.
import { describe, expect, it, vi } from 'vitest';

import { YOUTUBE_PLAYER_STATE } from '../src/youtube';
import { readClock, readDuration, readPlayerState } from '../src/youtube-api';
import {
    localPlaybackOf,
    presenceOf,
    youtubeErrorMessage,
    youtubePlayerVars,
} from '../src/youtube-player-state';

vi.mock('../src/youtube-api', () => ({
    readClock: vi.fn(),
    readDuration: vi.fn(),
    readPlayerState: vi.fn(),
}));

const PLAYER = {} as never;

describe('localPlaybackOf', () => {
    it('is null while the clock cannot be read', () => {
        vi.mocked(readClock).mockReturnValue(null);
        expect(localPlaybackOf(PLAYER, false)).toBeNull();
    });

    it('reports the position, rate, duration and the playing state', () => {
        vi.mocked(readClock).mockReturnValue({ rate: 1.5, timeSec: 12.5 } as never);
        vi.mocked(readDuration).mockReturnValue(100);
        vi.mocked(readPlayerState).mockReturnValue(YOUTUBE_PLAYER_STATE.playing);
        expect(localPlaybackOf(PLAYER, true)).toEqual({
            buffering: true,
            currentTimeSec: 12.5,
            durationSec: 100,
            ended: false,
            paused: false,
            playbackRate: 1.5,
        });
    });

    it('marks an ended video as ended and paused', () => {
        vi.mocked(readClock).mockReturnValue({ rate: 1, timeSec: 99 } as never);
        vi.mocked(readDuration).mockReturnValue(99);
        vi.mocked(readPlayerState).mockReturnValue(YOUTUBE_PLAYER_STATE.ended);
        const state = localPlaybackOf(PLAYER, false);
        expect(state?.ended).toBe(true);
        expect(state?.paused).toBe(true);
    });
});

describe('presenceOf', () => {
    it('is null while the clock cannot be read', () => {
        vi.mocked(readClock).mockReturnValue(null);
        expect(presenceOf(PLAYER, false, null)).toBeNull();
    });

    it('reports the position in whole milliseconds, never below zero', () => {
        vi.mocked(readPlayerState).mockReturnValue(YOUTUBE_PLAYER_STATE.paused);
        vi.mocked(readClock).mockReturnValue({ rate: 1, timeSec: 1.2345 } as never);
        expect(presenceOf(PLAYER, false, null)?.currentTimeMs).toBe(1235);
        vi.mocked(readClock).mockReturnValue({ rate: 1, timeSec: -3 } as never);
        expect(presenceOf(PLAYER, false, null)?.currentTimeMs).toBe(0);
    });

    it('carries the error and the loading flag', () => {
        vi.mocked(readClock).mockReturnValue({ rate: 1, timeSec: 0 } as never);
        vi.mocked(readPlayerState).mockReturnValue(YOUTUBE_PLAYER_STATE.paused);
        expect(presenceOf(PLAYER, true, 'youtube error 150')).toEqual({
            currentTimeMs: 0,
            error: 'youtube error 150',
            loading: true,
            paused: true,
        });
    });
});

describe('youtubeErrorMessage', () => {
    it('names the code when the player sends one', () => {
        expect(youtubeErrorMessage(150)).toBe('youtube error 150');
    });

    it('falls back to a plain message without a code', () => {
        expect(youtubeErrorMessage(undefined)).toBe('youtube error');
    });
});

describe('youtubePlayerVars', () => {
    it('hides the controls, keeps the origin and turns off related videos', () => {
        expect(youtubePlayerVars('https://room.example')).toEqual({
            controls: 0,
            origin: 'https://room.example',
            playsinline: 1,
            rel: 0,
        });
    });
});

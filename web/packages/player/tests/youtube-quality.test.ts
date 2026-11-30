import { describe, expect, it, vi } from 'vitest';

import { type YTPlayer, readQualityLevels, setQualityLevel } from '../src/youtube-api';

function fakePlayer(overrides: Partial<YTPlayer> = {}): YTPlayer {
    return {
        cueVideoById: vi.fn(),
        destroy: vi.fn(),
        getAvailablePlaybackRates: () => [1],
        getAvailableQualityLevels: () => ['hd1080', 'hd720', 'large', 'medium'],
        getCurrentTime: () => 0,
        getDuration: () => 0,
        getOption: () => null,
        getOptions: () => [],
        getPlaybackQuality: () => 'auto',
        getPlaybackRate: () => 1,
        getPlayerState: () => 1,
        getVideoData: () => ({}),
        getVolume: () => 100,
        isMuted: () => false,
        mute: vi.fn(),
        pauseVideo: vi.fn(),
        playVideo: vi.fn(),
        seekTo: vi.fn(),
        setOption: vi.fn(),
        setPlaybackQuality: vi.fn(),
        setPlaybackRate: vi.fn(),
        setVolume: vi.fn(),
        unMute: vi.fn(),
        ...overrides,
    };
}

describe('readQualityLevels labels', () => {
    it('labels hd ids as p heights and itag ids as their p heights', () => {
        const levels = readQualityLevels(
            fakePlayer({
                getAvailableQualityLevels: () => [
                    'hd2160',
                    'hd1440',
                    'hd1080',
                    'hd720',
                    'large',
                    'medium',
                    'small',
                    'tiny',
                ],
            }),
        ).levels.map((level) => level.label);
        expect(levels).toEqual(['2160p', '1440p', '1080p', '720p', '480p', '360p', '240p', '144p']);
    });

    it('labels highres as High and passes unknown ids through as their raw id', () => {
        expect(
            readQualityLevels(fakePlayer({ getAvailableQualityLevels: () => ['highres', 'weird'] }))
                .levels,
        ).toEqual([
            { id: 'highres', label: 'High' },
            { id: 'weird', label: 'weird' },
        ]);
    });
});

describe('readQualityLevels ordering', () => {
    it('orders best first and keeps unknown ids last in input order', () => {
        const levels = readQualityLevels(
            fakePlayer({
                getAvailableQualityLevels: () => [
                    'small',
                    'hd1080',
                    'medium',
                    'zzz',
                    'hd720',
                    'aaa',
                ],
            }),
        ).levels.map((level) => level.id);
        expect(levels).toEqual(['hd1080', 'hd720', 'medium', 'small', 'zzz', 'aaa']);
    });

    it('does not mutate the levels the player returned', () => {
        const raw = ['small', 'hd1080'];
        readQualityLevels(fakePlayer({ getAvailableQualityLevels: () => raw }));
        expect(raw).toEqual(['small', 'hd1080']);
    });

    it('drops empty and non-string entries and treats a non-list as none', () => {
        expect(
            readQualityLevels(
                fakePlayer({ getAvailableQualityLevels: () => ['', 7, 'hd720'] as string[] }),
            ).levels,
        ).toEqual([{ id: 'hd720', label: '720p' }]);
        expect(
            readQualityLevels(
                fakePlayer({
                    getAvailableQualityLevels: () => 'hd720' as unknown as string[],
                }),
            ).levels,
        ).toEqual([]);
    });
});

describe('readQualityLevels', () => {
    it('maps levels to labeled choices and reports the current quality', () => {
        const snapshot = readQualityLevels(fakePlayer());
        expect(snapshot.levels).toEqual([
            { id: 'hd1080', label: '1080p' },
            { id: 'hd720', label: '720p' },
            { id: 'large', label: '480p' },
            { id: 'medium', label: '360p' },
        ]);
        expect(snapshot.selected).toBe('auto');
    });

    it('reports no selection for an empty current quality', () => {
        expect(readQualityLevels(fakePlayer({ getPlaybackQuality: () => '' })).selected).toBeNull();
    });

    it('drops the auto pseudo-level from the choices', () => {
        const snapshot = readQualityLevels(
            fakePlayer({ getAvailableQualityLevels: () => ['auto', 'hd720'] }),
        );
        expect(snapshot.levels).toEqual([{ id: 'hd720', label: '720p' }]);
    });

    it('returns empty levels when the player is missing or the api throws', () => {
        expect(readQualityLevels(null)).toEqual({ levels: [], selected: null });
        expect(
            readQualityLevels(
                fakePlayer({
                    getAvailableQualityLevels: () => {
                        throw new Error('not ready');
                    },
                }),
            ),
        ).toEqual({ levels: [], selected: null });
    });
});

describe('setQualityLevel', () => {
    it('pins a level by id', () => {
        const player = fakePlayer();
        expect(setQualityLevel(player, 'hd720')).toBe(true);
        expect(player.setPlaybackQuality).toHaveBeenCalledWith('hd720');
    });

    it('maps auto back to the default (abr) value', () => {
        const player = fakePlayer();
        expect(setQualityLevel(player, null)).toBe(true);
        expect(player.setPlaybackQuality).toHaveBeenCalledWith('default');
    });

    it('fails closed without a player or on api errors', () => {
        expect(setQualityLevel(null, 'hd720')).toBe(false);
        expect(
            setQualityLevel(
                fakePlayer({
                    setPlaybackQuality: () => {
                        throw new Error('denied');
                    },
                }),
                'hd720',
            ),
        ).toBe(false);
    });
});

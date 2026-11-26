import { describe, expect, it, vi } from 'vitest';
import {
    qualityLabelFor,
    readQualityLevels,
    setQualityLevel,
    sortQualityIds,
    type YTPlayer,
} from './youtube-api';

function fakePlayer(overrides: Partial<YTPlayer> = {}): YTPlayer {
    return {
        playVideo: vi.fn(),
        pauseVideo: vi.fn(),
        seekTo: vi.fn(),
        getCurrentTime: () => 0,
        getDuration: () => 0,
        getVideoData: () => ({}),
        setPlaybackRate: vi.fn(),
        getPlaybackRate: () => 1,
        getAvailablePlaybackRates: () => [1],
        getAvailableQualityLevels: () => ['hd1080', 'hd720', 'large', 'medium'],
        getPlaybackQuality: () => 'auto',
        setPlaybackQuality: vi.fn(),
        setVolume: vi.fn(),
        getVolume: () => 100,
        mute: vi.fn(),
        unMute: vi.fn(),
        isMuted: () => false,
        getPlayerState: () => 1,
        cueVideoById: vi.fn(),
        getOptions: () => [],
        getOption: () => null,
        setOption: vi.fn(),
        destroy: vi.fn(),
        ...overrides,
    };
}

describe('qualityLabelFor', () => {
    it('maps hd ids to p labels', () => {
        expect(qualityLabelFor('hd2160')).toBe('2160p');
        expect(qualityLabelFor('hd1080')).toBe('1080p');
        expect(qualityLabelFor('hd720')).toBe('720p');
    });

    it('maps itag ids to p labels', () => {
        expect(qualityLabelFor('large')).toBe('480p');
        expect(qualityLabelFor('medium')).toBe('360p');
        expect(qualityLabelFor('small')).toBe('240p');
        expect(qualityLabelFor('tiny')).toBe('144p');
    });

    it('passes unknown ids through', () => {
        expect(qualityLabelFor('highres')).toBe('High');
        expect(qualityLabelFor('weird')).toBe('weird');
    });
});

describe('sortQualityIds', () => {
    it('orders best first and keeps unknown ids last in input order', () => {
        expect(sortQualityIds(['small', 'hd1080', 'medium', 'zzz', 'hd720', 'aaa'])).toEqual([
            'hd1080',
            'hd720',
            'medium',
            'small',
            'zzz',
            'aaa',
        ]);
    });

    it('does not mutate the input', () => {
        const ids = ['small', 'hd1080'];
        sortQualityIds(ids);
        expect(ids).toEqual(['small', 'hd1080']);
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

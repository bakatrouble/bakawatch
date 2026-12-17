// Unit tests for the youtube-media list facades: rendition selection
// forwarding and caption track mode forwarding, with event delivery.
import { describe, expect, it, vi } from 'vitest';

import {
    YoutubeCaptionTrackList,
    YoutubeVideoRenditionList,
} from '../../../src/components/youtube/youtube-media-lists';

const LEVELS = [
    { height: 1080, id: 'hd1080', label: '1080p' },
    { height: 720, id: 'hd720', label: '720p' },
];

describe('YoutubeVideoRenditionList', () => {
    it('iterates and indexes the replaced levels', () => {
        const list = new YoutubeVideoRenditionList(vi.fn());
        list.replace(LEVELS, 'hd720');
        expect(list.length).toBe(2);
        expect([...list].map((item) => item.id)).toEqual(['hd1080', 'hd720']);
        expect(list.getRenditionById('hd720')).toMatchObject({
            active: true,
            height: 720,
            selected: true,
            width: 1280,
        });
        expect(list.getRenditionById('hd1080')).toMatchObject({ selected: false });
        expect(list.selectedIndex).toBe(1);
    });

    it('forwards selectedIndex writes to the provider and updates flags', () => {
        const onSelect = vi.fn();
        const list = new YoutubeVideoRenditionList(onSelect);
        list.replace(LEVELS, 'hd720');
        const events: string[] = [];
        list.addEventListener('change', () => events.push('change'));
        list.selectedIndex = 0;
        expect(onSelect).toHaveBeenCalledWith('hd1080');
        expect(list.getRenditionById('hd1080')?.selected).toBe(true);
        expect(list.getRenditionById('hd720')?.selected).toBe(false);
        expect(events).toEqual(['change']);
    });

    it('maps -1 to automatic', () => {
        const onSelect = vi.fn();
        const list = new YoutubeVideoRenditionList(onSelect);
        list.replace(LEVELS, 'hd720');
        list.selectedIndex = -1;
        expect(onSelect).toHaveBeenCalledWith(null);
        expect(list.selectedIndex).toBe(-1);
    });

    it('ignores out-of-range indices', () => {
        const onSelect = vi.fn();
        const list = new YoutubeVideoRenditionList(onSelect);
        list.replace(LEVELS, 'hd720');
        list.selectedIndex = 9;
        expect(onSelect).not.toHaveBeenCalled();
        expect(list.selectedIndex).toBe(1);
    });

    it('announces membership changes', () => {
        const list = new YoutubeVideoRenditionList(vi.fn());
        const events: string[] = [];
        for (const type of ['addtrack', 'removetrack', 'activechange', 'change']) {
            list.addEventListener(type, () => events.push(type));
        }
        list.replace(LEVELS, 'hd720');
        expect(events).toContain('addtrack');
        expect(events).toContain('change');
    });
});

const TRACKS = [
    { code: 'en', name: 'English' },
    { code: 'fr', name: 'French' },
];

function trackMode(list: YoutubeCaptionTrackList, id: string): 'disabled' | 'showing' {
    const track = list.getTrackById(id);
    if (!track) {
        throw new Error(`missing caption track ${id}`);
    }
    return track.mode;
}

function setTrackMode(
    list: YoutubeCaptionTrackList,
    id: string,
    mode: 'disabled' | 'showing',
): void {
    const track = list.getTrackById(id);
    if (!track) {
        throw new Error(`missing caption track ${id}`);
    }
    track.mode = mode;
}

describe('YoutubeCaptionTrackList', () => {
    it('lists tracks with stable ids and the selected mode', () => {
        const list = new YoutubeCaptionTrackList(vi.fn());
        list.replace(TRACKS, 'en');
        expect(list.length).toBe(2);
        expect([...list].map((track) => track.id)).toEqual(['yt-caption:en', 'yt-caption:fr']);
        expect(trackMode(list, 'yt-caption:en')).toBe('showing');
        expect(trackMode(list, 'yt-caption:fr')).toBe('disabled');
    });

    it('forwards showing picks to the provider', () => {
        const onSelect = vi.fn();
        const list = new YoutubeCaptionTrackList(onSelect);
        list.replace(TRACKS, null);
        const events: string[] = [];
        list.addEventListener('change', () => events.push('change'));
        setTrackMode(list, 'yt-caption:fr', 'showing');
        expect(onSelect).toHaveBeenCalledWith('fr');
        expect(events).toEqual(['change']);
    });

    it('forwards Off (disabling the selected track) to the provider', () => {
        const onSelect = vi.fn();
        const list = new YoutubeCaptionTrackList(onSelect);
        list.replace(TRACKS, 'en');
        onSelect.mockClear();
        // showOnly(null): the skin disables every track in list order.
        setTrackMode(list, 'yt-caption:en', 'disabled');
        setTrackMode(list, 'yt-caption:fr', 'disabled');
        expect(onSelect).toHaveBeenCalledTimes(1);
        expect(onSelect).toHaveBeenCalledWith(null);
    });

    it('does not clear the provider when a non-selected track is disabled', () => {
        const onSelect = vi.fn();
        const list = new YoutubeCaptionTrackList(onSelect);
        list.replace(TRACKS, 'en');
        onSelect.mockClear();
        setTrackMode(list, 'yt-caption:fr', 'disabled');
        expect(onSelect).not.toHaveBeenCalled();
    });

    it('announces membership changes', () => {
        const list = new YoutubeCaptionTrackList(vi.fn());
        const events: string[] = [];
        for (const type of ['addtrack', 'removetrack', 'change']) {
            list.addEventListener(type, () => events.push(type));
        }
        list.replace(TRACKS, null);
        expect(events).toEqual(expect.arrayContaining(['addtrack', 'removetrack', 'change']));
    });

    it('stays silent when the refresh changes nothing', () => {
        const list = new YoutubeCaptionTrackList(vi.fn());
        list.replace(TRACKS, 'en');
        const events: string[] = [];
        list.addEventListener('change', () => events.push('change'));
        list.replace(TRACKS, 'en');
        expect(events).toEqual([]);
    });
});

describe('YoutubeVideoRenditionList indices', () => {
    it('reads each rendition by index, and drops an index the list no longer has', () => {
        const list = new YoutubeVideoRenditionList(() => {});
        list.replace(LEVELS, 'hd720');
        expect((list as unknown as Record<number, { id: string }>)[0]?.id).toBe('hd1080');
        expect((list as unknown as Record<number, { id: string }>)[1]?.id).toBe('hd720');

        list.replace([LEVELS[0]!], 'hd1080');
        expect(list.length).toBe(1);
        expect((list as unknown as Record<number, unknown>)[1]).toBeUndefined();
    });
});

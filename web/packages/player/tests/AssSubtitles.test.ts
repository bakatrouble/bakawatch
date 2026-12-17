// @vitest-environment happy-dom
// The ASS overlay drives one engine per (video, track). These tests mount it inside a
// <video-player> host with a real <video>, and replace the engine with a counted stub.
import { flushPromises, mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import AssSubtitles from '../src/components/video/AssSubtitles.vue';
import type { CaptionChoice } from '../src/media-choices';

interface EngineStub {
    src: string;
    destroy: ReturnType<typeof vi.fn>;
}

const engines: EngineStub[] = [];

vi.mock('../src/ass-renderer', () => ({
    createAssRenderer: vi.fn((_video: HTMLVideoElement, src: string) => {
        const engine: EngineStub = { destroy: vi.fn(async () => {}), src };
        engines.push(engine);
        return engine;
    }),
}));

vi.mock('../src/playerLog', () => ({ playerLog: vi.fn() }));

function assTrack(src: string): CaptionChoice {
    return {
        fonts: [],
        format: 'ass',
        id: src,
        isDefault: false,
        kind: 'subtitles',
        label: src,
        language: null,
        src,
    };
}

let host: HTMLElement = document.createElement('video-player');

function mountOverlay(track: CaptionChoice | null) {
    return mount(AssSubtitles, {
        attachTo: host,
        props: { track },
    });
}

beforeEach(() => {
    engines.length = 0;
    host = document.createElement('video-player');
    host.append(document.createElement('video'));
    document.body.append(host);
});

afterEach(() => {
    host.remove();
    vi.clearAllMocks();
});

describe('AssSubtitles engine lifecycle', () => {
    it('starts one engine for a same-origin track on the video', async () => {
        mountOverlay(assTrack('/api/media/a.ass'));
        await flushPromises();
        expect(engines.map((engine) => engine.src)).toEqual(['/api/media/a.ass']);
    });

    it('does not start an engine for a cross-origin track', async () => {
        mountOverlay(assTrack('https://elsewhere.example/a.ass'));
        await flushPromises();
        expect(engines).toEqual([]);
    });

    it('destroys the old engine before the next track gets its own', async () => {
        const wrapper = mountOverlay(assTrack('/api/media/a.ass'));
        await flushPromises();
        await wrapper.setProps({ track: assTrack('/api/media/b.ass') });
        await flushPromises();

        const [first, second] = engines;
        expect(first?.destroy).toHaveBeenCalledTimes(1);
        expect(second?.src).toBe('/api/media/b.ass');
        expect(second?.destroy).not.toHaveBeenCalled();
    });

    it('leaves one live engine when the track changes twice in the same tick', async () => {
        const wrapper = mountOverlay(assTrack('/api/media/a.ass'));
        await flushPromises();
        wrapper.setProps({ track: assTrack('/api/media/b.ass') });
        wrapper.setProps({ track: assTrack('/api/media/c.ass') });
        await flushPromises();

        const live = engines.filter((engine) => engine.destroy.mock.calls.length === 0);
        expect(live.map((engine) => engine.src)).toEqual(['/api/media/c.ass']);
    });

    it('starts one engine when the DOM changes while the first engine is still loading', async () => {
        // onMounted starts a pass; the host mutation starts another before the first has
        // finished loading the engine. The second must wait, not start a second engine.
        mountOverlay(assTrack('/api/media/a.ass'));
        host.append(document.createElement('span'));
        await flushPromises();
        await flushPromises();

        expect(engines.map((engine) => engine.src)).toEqual(['/api/media/a.ass']);
        expect(engines[0]?.destroy).not.toHaveBeenCalled();
    });

    it('destroys the engine and starts none when the track is cleared', async () => {
        const wrapper = mountOverlay(assTrack('/api/media/a.ass'));
        await flushPromises();
        await wrapper.setProps({ track: null });
        await flushPromises();

        expect(engines).toHaveLength(1);
        expect(engines[0]?.destroy).toHaveBeenCalledTimes(1);
    });

    it('destroys the engine when the overlay unmounts', async () => {
        const wrapper = mountOverlay(assTrack('/api/media/a.ass'));
        await flushPromises();
        wrapper.unmount();
        await flushPromises();

        expect(engines[0]?.destroy).toHaveBeenCalledTimes(1);
    });
});

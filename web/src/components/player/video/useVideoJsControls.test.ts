import { describe, expect, it, vi } from 'vitest';
import { type PlayableMedia, useVideoJsControls } from './useVideoJsControls';

function refusal(): Error {
    const error = new Error('blocked');
    error.name = 'NotAllowedError';
    return error;
}

// Media double whose play() settles with the queued outcomes in order.
function fakeMedia(outcomes: Array<'ok' | 'refused' | 'other'>): PlayableMedia {
    const queue = [...outcomes];
    const media = {
        muted: false,
        paused: true,
        currentTime: 0,
        playbackRate: 1,
        play: vi.fn(() => {
            const next = queue.shift() ?? 'ok';
            if (next === 'refused') {
                return Promise.reject(refusal());
            }
            if (next === 'other') {
                const error = new Error('abort');
                error.name = 'AbortError';
                return Promise.reject(error);
            }
            media.paused = false;
            return Promise.resolve();
        }),
        pause: vi.fn(),
    };
    return media as unknown as PlayableMedia;
}

async function settle(): Promise<void> {
    await new Promise((resolve) => setTimeout(resolve, 0));
}

describe('useVideoJsControls.play', () => {
    it('plays without reporting when the browser allows it', async () => {
        const media = fakeMedia(['ok']);
        const notify = vi.fn();
        useVideoJsControls(() => media, notify).play();
        await settle();
        expect(media.paused).toBe(false);
        expect(notify).not.toHaveBeenCalled();
    });

    it('retries muted after a refusal and does not report when the retry plays', async () => {
        const media = fakeMedia(['refused', 'ok']);
        const notify = vi.fn();
        useVideoJsControls(() => media, notify).play();
        await settle();
        expect(media.muted).toBe(true);
        expect(media.paused).toBe(false);
        expect(notify).not.toHaveBeenCalled();
    });

    it('reports a blocked prompt only when the muted retry is refused too', async () => {
        const media = fakeMedia(['refused', 'refused']);
        const notify = vi.fn();
        useVideoJsControls(() => media, notify).play();
        await settle();
        expect(media.muted).toBe(true);
        expect(media.paused).toBe(true);
        expect(notify).toHaveBeenCalledTimes(1);
    });

    it('does not report non-policy errors', async () => {
        const media = fakeMedia(['other']);
        const notify = vi.fn();
        useVideoJsControls(() => media, notify).play();
        await settle();
        expect(media.muted).toBe(false);
        expect(notify).not.toHaveBeenCalled();
    });
});

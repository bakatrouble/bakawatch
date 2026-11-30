import type { RoomPlayback } from '@bakawatch/player/sync.ts';
import { describe, expect, it, vi } from 'vitest';
import { nextTick, ref } from 'vue';
import { useBufferingWaitToast } from '../../src/composables/useBufferingWaitToast';

interface ToastRecord {
    id?: string | number;
    type?: string;
    title?: string;
    description?: string;
    action?: { label: string; onClick: () => void };
}

// The toast list the app's toaster would render. Like sonner, a call with the
// id of a toast already shown updates that toast instead of adding one.
const fake = vi.hoisted(() => {
    const toasts: ToastRecord[] = [];
    let counter = 0;
    const clock = { nowMs: 5_000 };
    const show = (type: string, title: string, data: ToastRecord = {}) => {
        const id = data.id ?? `toast-${++counter}`;
        const record = { ...data, id, type, title };
        const index = toasts.findIndex((item) => item.id === id);
        if (index === -1) {
            toasts.push(record);
        } else {
            toasts[index] = { ...toasts[index], ...record };
        }
        return id;
    };
    return { toasts, show, clock };
});

vi.mock('@bakawatch/player/server-clock.ts', () => ({
    serverNowEstimateMs: () => fake.clock.nowMs,
}));

vi.mock('vue-sonner', () => ({
    toast: Object.assign((title: string, data?: ToastRecord) => fake.show('default', title, data), {
        error: (title: string, data?: ToastRecord) => fake.show('error', title, data),
        success: (title: string, data?: ToastRecord) => fake.show('success', title, data),
        warning: (title: string, data?: ToastRecord) => fake.show('warning', title, data),
        loading: (title: string, data?: ToastRecord) => fake.show('loading', title, data),
        dismiss: (id: string | number) => {
            const index = fake.toasts.findIndex((item) => item.id === id);
            if (index !== -1) {
                fake.toasts.splice(index, 1);
            }
        },
    }),
}));

function playbackWith(overrides: Partial<RoomPlayback>): RoomPlayback {
    return {
        paused: false,
        positionSec: 0,
        playbackRate: 1,
        serverNowMs: 1_000,
        itemId: 'item-1',
        wait: null,
        stallNotice: null,
        ...overrides,
    };
}

function setup(options: { canRelease?: boolean; onRelease?: () => void; self?: string } = {}) {
    const playback = ref<RoomPlayback | null>(null);
    const presence = ref([
        { userId: 'u1', name: 'Ada' },
        { userId: 'u2', name: 'Lin' },
    ]);
    useBufferingWaitToast({
        playback: () => playback.value,
        presence: () => presence.value,
        selfUserId: () => options.self ?? 'me',
        canRelease: () => options.canRelease ?? false,
        onRelease: options.onRelease ?? ((): void => undefined),
    });
    return { playback };
}

async function show(playback: { value: RoomPlayback | null }, value: RoomPlayback): Promise<void> {
    playback.value = value;
    await nextTick();
}

describe('useBufferingWaitToast', () => {
    it('shows one in-progress toast naming the stalled viewers', async () => {
        fake.toasts.length = 0;
        const { playback } = setup();
        await show(playback, playbackWith({ wait: { viewers: ['u1'], capped: [] } }));
        expect(fake.toasts).toHaveLength(1);
        expect(fake.toasts[0]).toMatchObject({
            id: 'room-wait',
            type: 'loading',
            title: 'Playback is waiting',
            description: 'Waiting for Ada...',
        });
        expect(fake.toasts[0]?.action).toBeUndefined();
    });

    it('offers the owner Play anyway as the toast action', async () => {
        fake.toasts.length = 0;
        const onRelease = vi.fn();
        const { playback } = setup({ canRelease: true, onRelease });
        await show(playback, playbackWith({ wait: { viewers: ['u1', 'u2'], capped: [] } }));
        expect(fake.toasts[0]?.description).toBe('Waiting for Ada, Lin...');
        expect(fake.toasts[0]?.action).toEqual({ label: 'Play anyway', onClick: onRelease });
    });

    it('shows no toast when the wait is only this viewer own buffering', async () => {
        fake.toasts.length = 0;
        const { playback } = setup({ self: 'u1' });
        await show(playback, playbackWith({ wait: { viewers: ['u1'], capped: [] } }));
        expect(fake.toasts).toHaveLength(0);
    });

    it('names only the other viewers when this viewer is one of several', async () => {
        fake.toasts.length = 0;
        const { playback } = setup({ self: 'u1' });
        await show(playback, playbackWith({ wait: { viewers: ['u1', 'u2'], capped: [] } }));
        expect(fake.toasts).toHaveLength(1);
        expect(fake.toasts[0]?.description).toBe('Waiting for Lin...');
    });

    it('still shows the toast and Play anyway to an owner stalled alone, with no one else to drop', async () => {
        fake.toasts.length = 0;
        const onRelease = vi.fn();
        const { playback } = setup({ self: 'u1', canRelease: true, onRelease });
        await show(playback, playbackWith({ wait: { viewers: ['u1'], capped: [] } }));
        expect(fake.toasts).toHaveLength(1);
        expect(fake.toasts[0]?.description).toBe('Waiting for Ada...');
        expect(fake.toasts[0]?.action).toEqual({ label: 'Play anyway', onClick: onRelease });
    });

    it('updates the same toast when the waiting viewers change', async () => {
        fake.toasts.length = 0;
        const { playback } = setup();
        await show(playback, playbackWith({ wait: { viewers: ['u1'], capped: [] } }));
        await show(playback, playbackWith({ wait: { viewers: ['u1', 'u2'], capped: [] } }));
        expect(fake.toasts).toHaveLength(1);
        expect(fake.toasts[0]?.description).toBe('Waiting for Ada, Lin...');
    });

    it('removes the toast when the room stops waiting', async () => {
        fake.toasts.length = 0;
        const { playback } = setup();
        await show(playback, playbackWith({ wait: { viewers: ['u1'], capped: [] } }));
        await show(playback, playbackWith({ wait: null }));
        expect(fake.toasts).toHaveLength(0);
    });

    it('toasts the stall notice once per notice', async () => {
        fake.toasts.length = 0;
        const { playback } = setup();
        await show(playback, playbackWith({ stallNotice: { userIds: ['u1'], atMs: 5_000 } }));
        expect(fake.toasts).toHaveLength(1);
        expect(fake.toasts[0]).toMatchObject({
            title: 'Playback resumed',
            description: 'Stopped waiting for Ada after 30 s',
            type: 'warning',
        });
        // The same notice on a later control frame does not toast again.
        await show(playback, playbackWith({ stallNotice: { userIds: ['u1'], atMs: 5_000 } }));
        expect(fake.toasts).toHaveLength(1);
        await show(playback, playbackWith({ stallNotice: { userIds: ['u1'], atMs: 6_000 } }));
        expect(fake.toasts).toHaveLength(2);
    });
});

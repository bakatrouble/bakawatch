import { describe, expect, it, vi } from 'vitest';
import { nextTick } from 'vue';
import { PROGRESS_TOAST_ICON, useRoomToast } from './useRoomToast';

interface ToastRecord {
    id: string | number;
    title?: string;
    description?: string;
    color?: string;
    icon?: string;
    duration?: number;
    close?: boolean;
    actions?: { label: string }[];
    ui?: { icon?: string };
}

// The toast list the app's toaster would render; the composable reads it to
// decide between adding and updating.
const fake = vi.hoisted(() => {
    const toasts: ToastRecord[] = [];
    let counter = 0;
    return { toasts, nextId: () => `toast-${++counter}` };
});

vi.mock('@nuxt/ui/composables', () => ({
    useToast: () => ({
        toasts: { value: fake.toasts },
        add: (body: ToastRecord) => {
            const record = { ...body, id: body.id ?? fake.nextId() };
            const index = fake.toasts.findIndex((item) => item.id === record.id);
            if (index === -1) {
                fake.toasts.push(record);
            } else {
                fake.toasts[index] = { ...fake.toasts[index], ...record };
            }
            return record;
        },
        update: (id: string | number, patch: Partial<ToastRecord>) => {
            const index = fake.toasts.findIndex((item) => item.id === id);
            if (index !== -1) {
                fake.toasts[index] = { ...fake.toasts[index], ...patch };
            }
        },
        remove: (id: string | number) => {
            const index = fake.toasts.findIndex((item) => item.id === id);
            if (index !== -1) {
                fake.toasts.splice(index, 1);
            }
        },
        clear: () => {
            fake.toasts.length = 0;
        },
    }),
}));

describe('useRoomToast', () => {
    it('adds an event toast in the requested colour', () => {
        fake.toasts.length = 0;
        const toasts = useRoomToast();
        toasts.error('Room error', 'The playlist is full.');
        expect(fake.toasts).toHaveLength(1);
        expect(fake.toasts[0]).toMatchObject({
            title: 'Room error',
            description: 'The playlist is full.',
            color: 'error',
        });
        // An event auto-dismisses: no explicit duration or close override.
        expect(fake.toasts[0]?.duration).toBeUndefined();
        expect(fake.toasts[0]?.close).toBeUndefined();
    });

    it('raises one in-progress toast: spinner, no auto-dismiss, no close button', () => {
        fake.toasts.length = 0;
        const toasts = useRoomToast();
        toasts.progress('room-wait', {
            title: 'Playback is waiting',
            description: 'Waiting for Ada…',
        });
        expect(fake.toasts).toHaveLength(1);
        expect(fake.toasts[0]).toMatchObject({
            id: 'room-wait',
            title: 'Playback is waiting',
            description: 'Waiting for Ada…',
            icon: PROGRESS_TOAST_ICON,
            duration: 0,
            close: false,
            ui: { icon: 'animate-spin' },
        });
    });

    it('updates the same toast in place instead of stacking', () => {
        fake.toasts.length = 0;
        const toasts = useRoomToast();
        const onRelease = vi.fn();
        toasts.progress('room-wait', {
            title: 'Playback is waiting',
            description: 'Waiting for Ada…',
        });
        toasts.progress('room-wait', {
            title: 'Playback is waiting',
            description: 'Waiting for Ada, Lin…',
            action: { label: 'Play anyway', onClick: onRelease },
        });
        expect(fake.toasts).toHaveLength(1);
        expect(fake.toasts[0]?.description).toBe('Waiting for Ada, Lin…');
        expect(fake.toasts[0]?.actions).toEqual([{ label: 'Play anyway', onClick: onRelease }]);
    });

    it('clears an in-progress toast when its state ends', async () => {
        fake.toasts.length = 0;
        const toasts = useRoomToast();
        toasts.progress('room-wait', { title: 'Playback is waiting' });
        toasts.clearProgress('room-wait');
        await nextTick();
        expect(fake.toasts).toHaveLength(0);
    });

    it('dispose removes the progress toasts it owns and keeps event toasts', async () => {
        fake.toasts.length = 0;
        const toasts = useRoomToast();
        toasts.progress('room-wait', { title: 'Playback is waiting' });
        toasts.progress('room-connection', { title: 'Reconnecting…' });
        toasts.error('Room error', 'Kept.');
        toasts.dispose();
        await nextTick();
        expect(fake.toasts.map((toast) => toast.title)).toEqual(['Room error']);
    });
});

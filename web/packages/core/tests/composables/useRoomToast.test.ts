import { useRoomToast } from '@bakawatch/shared/composables/useRoomToast.ts';
import { describe, expect, it, vi } from 'vitest';
import { nextTick } from 'vue';

interface ToastRecord {
    id: string | number;
    type?: string;
    title?: string;
    description?: string;
    duration?: number;
    closeButton?: boolean;
    action?: { label: string; onClick: () => void };
}

// The toast list the app's toaster would render. Like sonner, a call with the
// id of a toast already shown updates that toast; a call without one adds a new one.
const fake = vi.hoisted(() => {
    const toasts: ToastRecord[] = [];
    let counter = 0;
    const nextId = () => `toast-${++counter}`;
    const show = (type: string, title: string, data: Partial<ToastRecord> = {}) => {
        const id = data.id ?? nextId();
        const record = { ...data, id, title, type };
        const index = toasts.findIndex((item) => item.id === id);
        if (index === -1) {
            toasts.push(record);
        } else {
            toasts[index] = { ...toasts[index], ...record };
        }
        return id;
    };
    return { show, toasts };
});

vi.mock('vue-sonner', () => ({
    toast: Object.assign(
        (title: string, data?: Partial<ToastRecord>) => fake.show('default', title, data),
        {
            dismiss: (id: string | number) => {
                const index = fake.toasts.findIndex((item) => item.id === id);
                if (index !== -1) {
                    fake.toasts.splice(index, 1);
                }
            },
            error: (title: string, data?: Partial<ToastRecord>) => fake.show('error', title, data),
            loading: (title: string, data?: Partial<ToastRecord>) =>
                fake.show('loading', title, data),
            success: (title: string, data?: Partial<ToastRecord>) =>
                fake.show('success', title, data),
            warning: (title: string, data?: Partial<ToastRecord>) =>
                fake.show('warning', title, data),
        },
    ),
}));

describe('useRoomToast', () => {
    it('adds an event toast in the requested type', () => {
        fake.toasts.length = 0;
        const toasts = useRoomToast();
        toasts.error('Room error', 'The playlist is full.');
        expect(fake.toasts).toHaveLength(1);
        expect(fake.toasts[0]).toMatchObject({
            description: 'The playlist is full.',
            title: 'Room error',
            type: 'error',
        });
        // An event auto-dismisses: no explicit duration or close override.
        expect(fake.toasts[0]?.duration).toBeUndefined();
        expect(fake.toasts[0]?.closeButton).toBeUndefined();
    });

    it('raises one in-progress toast: spinner, no auto-dismiss, no close button', () => {
        fake.toasts.length = 0;
        const toasts = useRoomToast();
        toasts.progress('room-wait', {
            description: 'Waiting for Ada...',
            title: 'Playback is waiting',
        });
        expect(fake.toasts).toHaveLength(1);
        expect(fake.toasts[0]).toMatchObject({
            closeButton: false,
            description: 'Waiting for Ada...',
            duration: Infinity,
            id: 'room-wait',
            title: 'Playback is waiting',
            type: 'loading',
        });
    });

    it('updates the same toast in place instead of stacking', () => {
        fake.toasts.length = 0;
        const toasts = useRoomToast();
        const onRelease = vi.fn();
        toasts.progress('room-wait', {
            description: 'Waiting for Ada...',
            title: 'Playback is waiting',
        });
        toasts.progress('room-wait', {
            action: { label: 'Play anyway', onClick: onRelease },
            description: 'Waiting for Ada, Lin...',
            title: 'Playback is waiting',
        });
        expect(fake.toasts).toHaveLength(1);
        expect(fake.toasts[0]?.description).toBe('Waiting for Ada, Lin...');
        expect(fake.toasts[0]?.action).toEqual({ label: 'Play anyway', onClick: onRelease });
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
        toasts.progress('room-connection', { title: 'Reconnecting...' });
        toasts.error('Room error', 'Kept.');
        toasts.dispose();
        await nextTick();
        expect(fake.toasts.map((toast) => toast.title)).toEqual(['Room error']);
    });
});

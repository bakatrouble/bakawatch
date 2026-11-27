import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useConnectionToast } from './useConnectionToast';

// The first-connect notice waits one second before it speaks.
const NOTICE_DELAY_MS = 1000;
const TOAST_ID = 'room-connection';

interface ToastRecord {
    id?: string | number;
    title?: string;
    description?: string;
    color?: string;
}

const fake = vi.hoisted(() => {
    const toasts: ToastRecord[] = [];
    let counter = 0;
    return { toasts, nextId: () => `toast-${++counter}` };
});

vi.mock('@nuxt/ui/composables', () => ({
    useToast: () => ({
        toasts: { value: fake.toasts },
        add: (body: ToastRecord) => {
            fake.toasts.push({ id: body.id ?? fake.nextId(), ...body });
        },
        update: () => undefined,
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

function connectionTitle(): string | undefined {
    return fake.toasts.find((toast) => toast.id === TOAST_ID)?.title;
}

describe('useConnectionToast', () => {
    beforeEach(() => {
        fake.toasts.length = 0;
        vi.useFakeTimers();
    });

    afterEach(() => {
        vi.useRealTimers();
    });

    it('stays quiet when the first connect succeeds quickly', () => {
        const connection = useConnectionToast();
        connection.onStatus('connecting');
        vi.advanceTimersByTime(NOTICE_DELAY_MS - 1);
        expect(fake.toasts).toHaveLength(0);
        connection.onStatus('open');
        vi.advanceTimersByTime(NOTICE_DELAY_MS * 2);
        expect(fake.toasts).toHaveLength(0);
    });

    it('names a first connect that takes longer than a second', () => {
        const connection = useConnectionToast();
        connection.onStatus('connecting');
        vi.advanceTimersByTime(NOTICE_DELAY_MS - 1);
        expect(fake.toasts).toHaveLength(0);
        vi.advanceTimersByTime(1);
        expect(fake.toasts).toHaveLength(1);
        expect(fake.toasts[0]).toMatchObject({
            id: TOAST_ID,
            title: 'Reconnecting…',
            description: 'Still connecting to the room.',
        });
        connection.onStatus('open');
        expect(fake.toasts).toHaveLength(0);
    });

    it('shows one reconnecting toast on a drop and clears it with a success toast', () => {
        const connection = useConnectionToast();
        connection.onStatus('connecting');
        connection.onStatus('open');
        connection.onStatus('reconnecting');
        expect(connectionTitle()).toBe('Reconnecting…');
        expect(fake.toasts[0]?.description).toBe('The connection to the room dropped. Retrying.');
        // A second status flip updates the same toast, it does not stack.
        connection.onStatus('reconnecting');
        expect(fake.toasts.filter((toast) => toast.id === TOAST_ID)).toHaveLength(1);
        connection.onStatus('open');
        expect(connectionTitle()).toBeUndefined();
        expect(fake.toasts).toHaveLength(1);
        expect(fake.toasts[0]).toMatchObject({
            title: 'Reconnected',
            description: 'You are back in the room.',
            color: 'success',
        });
    });

    it('clears the toast without a success when the page closes the socket', () => {
        const connection = useConnectionToast();
        connection.onStatus('connecting');
        connection.onStatus('open');
        connection.onStatus('reconnecting');
        connection.onStatus('closed');
        expect(fake.toasts).toHaveLength(0);
    });

    it('dispose stops a pending first-connect notice', () => {
        const connection = useConnectionToast();
        connection.onStatus('connecting');
        connection.dispose();
        vi.advanceTimersByTime(NOTICE_DELAY_MS * 2);
        expect(fake.toasts).toHaveLength(0);
    });
});

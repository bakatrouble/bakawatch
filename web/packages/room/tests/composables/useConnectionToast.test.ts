import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { useConnectionToast } from '../../src/composables/useConnectionToast';

// The first-connect notice waits one second before it speaks.
const NOTICE_DELAY_MS = 1000;
const TOAST_ID = 'room-connection';

interface ToastRecord {
    id?: string | number;
    type?: string;
    title?: string;
    description?: string;
}

// The toast list the app's toaster would render. Like sonner, a call with the
// id of a toast already shown updates that toast instead of adding one.
const fake = vi.hoisted(() => {
    const toasts: ToastRecord[] = [];
    let counter = 0;
    const show = (type: string, title: string, data: ToastRecord = {}) => {
        const id = data.id ?? `toast-${++counter}`;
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
    toast: Object.assign((title: string, data?: ToastRecord) => fake.show('default', title, data), {
        dismiss: (id: string | number) => {
            const index = fake.toasts.findIndex((item) => item.id === id);
            if (index !== -1) {
                fake.toasts.splice(index, 1);
            }
        },
        error: (title: string, data?: ToastRecord) => fake.show('error', title, data),
        loading: (title: string, data?: ToastRecord) => fake.show('loading', title, data),
        success: (title: string, data?: ToastRecord) => fake.show('success', title, data),
        warning: (title: string, data?: ToastRecord) => fake.show('warning', title, data),
    }),
}));

function connectionTitle(): string | undefined {
    return fake.toasts.find((toast) => toast.id === TOAST_ID)?.title;
}

function expectDroppedToastShown(connection: ReturnType<typeof useConnectionToast>): void {
    expect(connectionTitle()).toBe('Reconnecting...');
    expect(fake.toasts[0]?.description).toBe('The connection to the room dropped. Retrying.');
    // A second status flip updates the same toast, it does not stack.
    connection.onStatus('reconnecting');
    expect(fake.toasts.filter((toast) => toast.id === TOAST_ID)).toHaveLength(1);
}

function expectReconnectedToast(): void {
    expect(connectionTitle()).toBeUndefined();
    expect(fake.toasts).toHaveLength(1);
    expect(fake.toasts[0]).toMatchObject({
        description: 'You are back in the room.',
        title: 'Reconnected',
        type: 'success',
    });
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
            description: 'Still connecting to the room.',
            id: TOAST_ID,
            title: 'Reconnecting...',
        });
        connection.onStatus('open');
        expect(fake.toasts).toHaveLength(0);
    });

    it('shows one reconnecting toast on a drop and clears it with a success toast', () => {
        const connection = useConnectionToast();
        connection.onStatus('connecting');
        connection.onStatus('open');
        connection.onStatus('reconnecting');
        expectDroppedToastShown(connection);
        connection.onStatus('open');
        expectReconnectedToast();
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

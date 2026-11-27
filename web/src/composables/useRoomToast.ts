// Room toasts: the one place the room pages shape their transient messages.
// A single event is an ordinary auto-dismissing toast. An ongoing condition is
// one in-progress toast under a stable id: a spinner, no auto-dismiss and no
// close button, updated in place instead of stacked, and cleared (or replaced
// by a short success toast) when the condition ends.
import type { ToastProps } from '@nuxt/ui/components/Toast.vue';
import { useToast } from '@nuxt/ui/composables';
import { nextTick } from 'vue';
import { reportUiError } from '../telemetry/ui-error';

// Watching glyph; the toast's icon slot class spins it.
const PROGRESS_TOAST_ICON = 'i-lucide-loader-circle';

// An in-progress toast action, e.g. the owner's "Play anyway".
interface RoomToastAction {
    label: string;
    onClick?: () => void;
}

interface RoomProgressToast {
    title: string;
    description?: string;
    action?: RoomToastAction;
}

type RoomToastColor = ToastProps['color'];

export function useRoomToast() {
    const toast = useToast();
    // Progress toasts this page owns, so unmount removes exactly those.
    const owned = new Set<string>();

    function event(color: RoomToastColor, title: string, description?: string): void {
        if (color === 'error') {
            reportUiError('room-toast', description ? `${title}: ${description}` : title);
        }
        toast.add({ title, description, color });
    }

    function error(title: string, description?: string): void {
        event('error', title, description);
    }

    function warning(title: string, description?: string): void {
        event('warning', title, description);
    }

    function success(title: string, description?: string): void {
        event('success', title, description);
    }

    // One toast per key: a later call with the same key updates it in place
    // instead of adding a second one.
    function progress(key: string, options: RoomProgressToast): void {
        const body = {
            title: options.title,
            description: options.description,
            color: 'neutral' as const,
            icon: PROGRESS_TOAST_ICON,
            duration: 0,
            close: false,
            actions: options.action ? [options.action] : undefined,
            ui: { icon: 'animate-spin' },
        };
        owned.add(key);
        if (toast.toasts.value.some((item) => item.id === key)) {
            toast.update(key, body);
            return;
        }
        toast.add({ id: key, ...body });
    }

    function clearProgress(key: string): void {
        owned.delete(key);
        toast.remove(key);
        // An add still in the queue, or an update from this tick, is only
        // removable once the toast list has settled.
        void nextTick().then(() => toast.remove(key));
    }

    function dispose(): void {
        for (const key of [...owned]) {
            clearProgress(key);
        }
    }

    return { error, warning, success, progress, clearProgress, dispose };
}

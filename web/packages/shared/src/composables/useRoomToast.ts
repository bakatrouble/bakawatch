// Room toasts: the one place the room pages shape their transient messages.
// A single event is an ordinary auto-dismissing toast. An ongoing condition is
// one in-progress toast under a stable id: a spinner, no auto-dismiss and no
// close button, updated in place instead of stacked, and cleared (or replaced
// by a short success toast) when the condition ends.
import { type Component, h } from 'vue';
import { toast } from 'vue-sonner';
import { reportUiError } from '../telemetry/ui-error';

// A description with a test id: sonner renders a component as the description.
function describedWith(description: string | undefined, testId: string | undefined) {
    if (testId === undefined) {
        return description;
    }
    const Description: Component = () =>
        h('span', __TEST_IDS__ ? { 'data-testid': testId } : {}, description);
    return Description;
}

// An in-progress toast action, e.g. the owner's "Play anyway".
interface RoomToastAction {
    label: string;
    onClick: () => void;
}

interface RoomProgressToast {
    title: string;
    description?: string;
    action?: RoomToastAction;
    /** Test hook on the toast element (vue-sonner renders it as data-testid). */
    testId?: string;
}

type RoomToastKind = 'error' | 'warning' | 'success';

export function useRoomToast() {
    // Progress toasts this page owns, so unmount removes exactly those.
    const owned = new Set<string>();

    function event(
        kind: RoomToastKind,
        title: string,
        description?: string,
        testId?: string,
    ): void {
        if (kind === 'error') {
            reportUiError('room-toast', description ? `${title}: ${description}` : title);
        }
        toast[kind](title, { description: describedWith(description, testId) });
    }

    function error(title: string, description?: string): void {
        event('error', title, description);
    }

    function warning(title: string, description?: string, testId?: string): void {
        event('warning', title, description, testId);
    }

    function success(title: string, description?: string): void {
        event('success', title, description);
    }

    // One toast per key: sonner updates a toast that shares its id instead of
    // adding a second one. The loading type spins and never auto-dismisses.
    function progress(key: string, options: RoomProgressToast): void {
        owned.add(key);
        toast.loading(options.title, {
            id: key,
            description: options.description,
            duration: Infinity,
            closeButton: false,
            action: options.action,
            testId: options.testId,
        });
    }

    function clearProgress(key: string): void {
        owned.delete(key);
        toast.dismiss(key);
    }

    function dispose(): void {
        for (const key of [...owned]) {
            clearProgress(key);
        }
    }

    return { error, warning, success, progress, clearProgress, dispose };
}

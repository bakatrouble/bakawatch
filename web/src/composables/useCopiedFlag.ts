// A "copied" flag that switches itself off after `ms` milliseconds. Setting it
// again restarts the timer; the timer is cleared on unmount.
import { onBeforeUnmount, ref } from 'vue';

export function useCopiedFlag(ms = 2000) {
    const copied = ref(false);
    let timer: ReturnType<typeof setTimeout> | null = null;

    function clearTimer(): void {
        if (timer !== null) {
            clearTimeout(timer);
            timer = null;
        }
    }

    function set(next: boolean): void {
        clearTimer();
        copied.value = next;
        if (next) {
            timer = setTimeout(() => {
                timer = null;
                copied.value = false;
            }, ms);
        }
    }

    onBeforeUnmount(clearTimer);

    return { copied, set };
}

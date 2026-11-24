// Visibility clock for the stopped-waiting note: shown for STALL_NOTICE_MS
// from the first room:control frame that carries a given notice (its `atMs`).
// A later frame with the same notice does not restart the window.
import { ref } from 'vue';
import { STALL_NOTICE_MS } from '../player/buffering-wait';

export function createStallNoticeClock() {
    const shown = ref(false);
    let noticeAt: number | null = null;
    let timer: number | null = null;

    function clear(): void {
        shown.value = false;
        noticeAt = null;
        if (timer !== null) {
            window.clearTimeout(timer);
            timer = null;
        }
    }

    function note(atMs: number | null): void {
        if (atMs === null || atMs === noticeAt) {
            return;
        }
        noticeAt = atMs;
        shown.value = true;
        if (timer !== null) {
            window.clearTimeout(timer);
        }
        timer = window.setTimeout(() => {
            timer = null;
            shown.value = false;
        }, STALL_NOTICE_MS);
    }

    return { shown, note, clear };
}

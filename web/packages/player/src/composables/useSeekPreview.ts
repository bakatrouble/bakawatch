// Seek-preview sender for the player surfaces (extracted from
// YoutubeIframePlayer.vue to keep the component under the file cap): the
// throttled `seek-preview` active frames while scrubbing plus the debounced
// release. Emits through the caller's emit function.

const SEEK_PREVIEW_THROTTLE_MS = 200;
const SEEK_END_DEBOUNCE_MS = 250;

export function useSeekPreview(emit: (active: boolean, targetMs: number | null) => void) {
    let lastPreviewSentAt = 0;
    let seekEndTimer: number | null = null;

    function scheduleSeekEnd(): void {
        if (seekEndTimer !== null) {
            window.clearTimeout(seekEndTimer);
        }
        seekEndTimer = window.setTimeout(() => {
            seekEndTimer = null;
            lastPreviewSentAt = 0;
            emit(false, null);
        }, SEEK_END_DEBOUNCE_MS);
    }

    function onScrub(targetSec: number): void {
        const now = Date.now();
        if (now - lastPreviewSentAt < SEEK_PREVIEW_THROTTLE_MS) {
            return;
        }
        lastPreviewSentAt = now;
        emit(true, Math.max(0, Math.round(targetSec * 1000)));
    }

    function dispose(): void {
        if (seekEndTimer !== null) {
            window.clearTimeout(seekEndTimer);
            seekEndTimer = null;
        }
    }

    return { dispose, onScrub, scheduleSeekEnd };
}

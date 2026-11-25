// Another viewer's live scrub: shown as "<name> is seeking to m:ss" until
// cleared or 5 s after the last update. One timer per store instance; the
// room store owns the ref so resetRoom() can drop it.
import { computed, ref } from 'vue';
import { formatMs } from './room-presence';

export interface ActiveSeekPreview {
    userId: string;
    name: string;
    targetMs: number;
}

const SEEK_PREVIEW_DISPLAY_MS = 5000;

export function useSeekPreview() {
    const seekPreview = ref<ActiveSeekPreview | null>(null);
    let seekPreviewTimer: number | null = null;

    function clearSeekPreview(): void {
        seekPreview.value = null;
        if (seekPreviewTimer !== null) {
            window.clearTimeout(seekPreviewTimer);
            seekPreviewTimer = null;
        }
    }

    // Show another viewer's scrub for 5 s from this update; each active
    // preview re-arms the timer, an inactive one clears immediately.
    function showSeekPreview(preview: ActiveSeekPreview): void {
        if (seekPreviewTimer !== null) {
            window.clearTimeout(seekPreviewTimer);
        }
        seekPreview.value = preview;
        seekPreviewTimer = window.setTimeout(() => {
            seekPreviewTimer = null;
            seekPreview.value = null;
        }, SEEK_PREVIEW_DISPLAY_MS);
    }

    // Player overlay text for another viewer's live scrub, or null.
    const seekPreviewText = computed<string | null>(() => {
        const preview = seekPreview.value;
        if (!preview) {
            return null;
        }
        return `${preview.name} is seeking to ${formatMs(preview.targetMs)}`;
    });

    return { seekPreview, seekPreviewText, clearSeekPreview, showSeekPreview };
}

// Subtitle tracks the player cannot show for the current item (SYNC-246):
// image subtitles (PGS, VobSub, DVB) that the server lists by label. The skin
// menu shows them disabled with a note, so the viewer sees they exist. The
// preferences composable publishes the current item's labels; a label never
// becomes a choice.
import { ref } from 'vue';

const published = ref<readonly string[]>([]);

export function publishUnavailableCaptions(labels: readonly string[]): void {
    published.value = labels;
}

export function useUnavailableCaptions() {
    return { published };
}

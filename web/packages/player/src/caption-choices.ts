// Caption picks from the control bar. The skin's captions button,
// hotkey and track menu still apply a pick to their own media element, so the
// provider-owned YouTube IFrame path keeps working; they also report it here,
// and the preferences composable records it (per-item preference, device
// on/off + language) and reconciles the player through the plain caption
// props. Same module-level hand-off as the switchable-audio chooser.
import { ref } from 'vue';

import type { CaptionPick } from './caption-selection';
import { captionsHidden } from './second-caption';

let picker: ((pick: CaptionPick) => void) | null = null;

// The preferences composable registers its handler while it is mounted.
export function registerCaptionPicker(next: ((pick: CaptionPick) => void) | null): void {
    picker = next;
}

export function requestCaptionPick(pick: CaptionPick): void {
    // Off hides the second track with the primary; on or a track pick brings captions back.
    captionsHidden.value = pick.kind === 'off';
    picker?.(pick);
}

// Subtitle tracks the player cannot show for the current item:
// image subtitles (PGS, VobSub, DVB) that the server lists by label. The skin
// menu shows them disabled with a note, so the viewer sees they exist. The
// preferences composable publishes the current item's labels; a label never
// becomes a choice.
const published = ref<readonly string[]>([]);

export function publishUnavailableCaptions(labels: readonly string[]): void {
    published.value = labels;
}

export function useUnavailableCaptions() {
    return { published };
}

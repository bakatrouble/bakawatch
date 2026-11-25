// Caption picks from the control bar (SYNC-268). The skin's captions button,
// hotkey and track menu still apply a pick to their own media element, so the
// provider-owned YouTube IFrame path keeps working; they also report it here,
// and the preferences composable records it (per-item preference, device
// on/off + language) and reconciles the player through the plain caption
// props. Same module-level hand-off as the switchable-audio chooser.
import type { CaptionPick } from './caption-selection';

let picker: ((pick: CaptionPick) => void) | null = null;

// The preferences composable registers its handler while it is mounted.
export function registerCaptionPicker(next: ((pick: CaptionPick) => void) | null): void {
    picker = next;
}

export function requestCaptionPick(pick: CaptionPick): void {
    picker?.(pick);
}

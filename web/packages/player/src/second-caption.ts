// The second subtitle track: a viewer's pick by engine label (see caption-selection engineLabels),
// kept for this session and separate from the primary caption choice. The overlays draw it on top of the primary
// track: WebVTT cues from a hidden text track (SkinSubtitles), styled ASS/SSA through a second
// engine (AssSubtitles). The menu writes it; nothing is stored with the item.
import { ref } from 'vue';

export const secondaryCaptionLabel = ref<string | null>(null);

// The captions toggle (button, hotkey) and the off pick hide the second track too; a track pick
// shows captions again. Session-level, like the label.
export const captionsHidden = ref(false);

export function setSecondaryCaptionLabel(label: string | null): void {
    secondaryCaptionLabel.value = label;
}

// The second track's label, or null when none is picked or it would repeat the primary one
// (a track cannot be drawn twice).
export function secondaryCaptionFor(primaryLabel: string | null): string | null {
    const label = secondaryCaptionLabel.value;
    return label === null || label === primaryLabel ? null : label;
}

// The menu's list for the second track: the primary track is left out (it is drawn already),
// unavailable rows stay listed, and the picked label is the one selected.
export function secondaryMenuView<T extends { id: string; label: string; disabled: boolean }>(
    list: readonly T[],
    offId: string,
    primaryLabel: string | null,
): { list: T[]; selected: string } {
    const kept = list.filter(
        (entry) => entry.id === offId || entry.disabled || entry.label !== primaryLabel,
    );
    const picked = secondaryCaptionLabel.value;
    // An unavailable row shares a label only by chance; it is never the picked track.
    const chosen = kept.find(
        (entry) => entry.id !== offId && !entry.disabled && entry.label === picked,
    );
    return { list: kept, selected: chosen?.id ?? offId };
}

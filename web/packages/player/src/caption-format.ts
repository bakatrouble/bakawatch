// The caption list and the item's caption selection, for the track menu. The engine's track
// list has no ASS/SSA tracks (they draw in the overlay) and no source format, so the player
// provides the room's caption list: the menu adds styled rows from it and tags each row with
// its source format (srt, vtt, ass, ssa).
import { type ComputedRef, type InjectionKey, computed, inject, provide } from 'vue';

import { type CaptionSelection, engineLabels } from './caption-selection';
import type { CaptionChoice } from './media-choices';

export interface CaptionMenuState {
    tracks: readonly CaptionChoice[];
    selection: CaptionSelection;
}

export type CaptionFormats = ReadonlyMap<string, string>;

const CAPTION_MENU: InjectionKey<ComputedRef<CaptionMenuState>> = Symbol('captionMenu');

export function provideCaptionMenu(state: () => CaptionMenuState): void {
    provide(CAPTION_MENU, computed(state));
}

export function useCaptionMenu(): ComputedRef<CaptionMenuState> {
    return inject(
        CAPTION_MENU,
        computed(() => ({ selection: { kind: 'default' } as CaptionSelection, tracks: [] })),
    );
}

// The format of each track by its engine label (see engineLabels); a track
// without a known format is left out.
export function formatsByLabel(captions: readonly CaptionChoice[]): CaptionFormats {
    const formats = new Map<string, string>();
    const labels = engineLabels(captions);
    for (const track of captions) {
        if (track.format !== '') {
            formats.set(labels.get(track.id) ?? track.label, track.format);
        }
    }
    return formats;
}

// The menu tag for a label: upper-case format, or null when unknown.
export function formatTag(formats: CaptionFormats, label: string): string | null {
    const format = formats.get(label);
    return format === undefined ? null : format.toUpperCase();
}

// Colour per source format, so the menu's tags read at a glance on the dark surface.
const FORMAT_TONES: Record<string, string> = {
    ass: 'border-amber-400/70 text-amber-300',
    srt: 'border-sky-400/60 text-sky-300',
    ssa: 'border-amber-400/70 text-amber-300',
    vtt: 'border-emerald-400/60 text-emerald-300',
};

// The tag's classes for a format; unknown formats keep the neutral tone.
export function formatToneClass(format: string): string {
    return FORMAT_TONES[format.toLowerCase()] ?? 'border-current/30 text-muted-foreground';
}

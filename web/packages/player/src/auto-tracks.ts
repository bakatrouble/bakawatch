// Auto-generated track split: which audio/caption tracks the
// skin hides behind the "Auto-generated" nested row. Captions split on the
// store track kind (`captions` = automatic, `subtitles` = manual); audio
// splits on the snapshot `autoDubbed` flag, matched by label below.
import { ref } from 'vue';

import type { AudioChoice } from './media-choices';

type AutoMenuKind = 'audio' | 'captions';

// A menu entry the split consumes: captions carry the store track kind,
// audio entries carry nothing extra (the label set decides).
interface SplittableMenuEntry {
    id: string;
    label: string;
    kind?: string | null;
}

// The current item's auto-dubbed audio labels, published by
// useViewerMediaPreferences (the only owner of per-item snapshot audios)
// for the skin menu to read. The store's audio track labels equal the HLS
// NAME (the snapshot label), so a store track is automatic exactly when its
// label is in this set; a label lands in the set only when every snapshot
// entry with that label is auto-dubbed, so ambiguous duplicates stay manual.
const currentAutoDubbedAudioLabels = ref<ReadonlySet<string>>(new Set());

export function setAutoDubbedAudioLabels(labels: Iterable<string>): void {
    currentAutoDubbedAudioLabels.value = new Set(labels);
}

export function useAutoDubbedAudioLabels(): typeof currentAutoDubbedAudioLabels {
    return currentAutoDubbedAudioLabels;
}

// Labels whose every snapshot entry is auto-dubbed; mixed or manual-only
// labels stay out so they keep their manual row.
function countLabelsByKind(audios: readonly Pick<AudioChoice, 'label' | 'autoDubbed'>[]): {
    auto: Map<string, number>;
    total: Map<string, number>;
} {
    const total = new Map<string, number>();
    const auto = new Map<string, number>();
    for (const track of audios) {
        total.set(track.label, (total.get(track.label) ?? 0) + 1);
        if (track.autoDubbed) {
            auto.set(track.label, (auto.get(track.label) ?? 0) + 1);
        }
    }
    return { auto, total };
}

// Labels whose every snapshot entry is auto-dubbed; mixed or manual-only
// labels stay out so they keep their manual row.
export function autoDubbedLabelSet(
    audios: readonly Pick<AudioChoice, 'label' | 'autoDubbed'>[],
): Set<string> {
    const { auto, total } = countLabelsByKind(audios);
    const labels = new Set<string>();
    for (const [label, count] of total) {
        if ((auto.get(label) ?? 0) === count) {
            labels.add(label);
        }
    }
    return labels;
}

function isAutoEntry(
    entry: SplittableMenuEntry,
    menuKind: AutoMenuKind,
    autoLabels: ReadonlySet<string>,
): boolean {
    if (menuKind === 'captions') {
        return entry.kind === 'captions';
    }
    return autoLabels.has(entry.label);
}

// Server order is kept in both lists; the Off row (no kind, captions only)
// always lands in manual.
export function splitMenuEntries<T extends SplittableMenuEntry>(
    entries: T[],
    menuKind: AutoMenuKind,
    autoLabels: ReadonlySet<string>,
): { manual: T[]; auto: T[] } {
    const manual: T[] = [];
    const auto: T[] = [];
    for (const entry of entries) {
        if (isAutoEntry(entry, menuKind, autoLabels)) {
            auto.push(entry);
        } else {
            manual.push(entry);
        }
    }
    return { auto, manual };
}

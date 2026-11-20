// Queue advance target for end-of-media (SYNC-144/145/146).
//
// The playlist is a queue: only skip and end-of-media move the playing
// item. When the ended item is still current and a next item exists, the
// player reports `playlist:advance` with the ended item's id; otherwise
// (stale end, last item, empty list) the room keeps its seek+pause stop.

export interface AdvanceCandidate {
    id: string;
}

// The ended item's id when an advance applies, else null. Pure: the page
// computes it from the snapshot rows and passes it to the player as the
// `advance-on-ended` prop.
export function advanceTargetForEnded(
    items: readonly AdvanceCandidate[],
    currentIndex: number,
    endedItemId: string,
): string | null {
    if (endedItemId === '' || currentIndex < 0 || currentIndex >= items.length) {
        return null;
    }
    if (items[currentIndex]?.id !== endedItemId) {
        return null;
    }
    return currentIndex + 1 < items.length ? endedItemId : null;
}

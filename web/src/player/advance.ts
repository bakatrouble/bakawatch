// Queue advance target for end-of-media.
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
    endedItemId: string,
): string | null {
    // The head is the current item; the last item is never advanced away.
    if (endedItemId === '' || items.length < 2) {
        return null;
    }
    return items[0]?.id === endedItemId ? endedItemId : null;
}

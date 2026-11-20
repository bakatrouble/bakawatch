// Stream-height mapping for quality pinning in the Video.js v10 player:
// streamId null means auto (adaptive), otherwise the player pins the
// rendition matching the chosen stream's height via
// selectVideoRendition(id) ('auto' returns to adaptive). No DOM or player
// access here so vitest can cover it.
import type { StreamChoice } from './media-choices';

// The stream height the player should pin for a chosen StreamChoice id, or
// null for auto (the default stream or an unknown id keeps ABR enabled).
export function heightForStreamId(streams: StreamChoice[], id: string | null): number | null {
    if (id === null) {
        return null;
    }
    const match = streams.find((stream) => stream.id === id) ?? null;
    if (!match || match.height === null) {
        return null;
    }
    return match.height > 0 ? match.height : null;
}

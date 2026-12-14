// Stream-height mapping for quality pinning in the Video.js v10 player:
// streamId null means auto (adaptive), otherwise the player pins the
// rendition matching the chosen stream's height via
// selectVideoRendition(id) ('auto' returns to adaptive). Streams that each
// carry their own source (a Jellyfin ladder: one master per quality, each
// with its own MaxHeight) are instead loaded directly: the chosen stream's
// src becomes the player source, and the quality menu lists the streams.
// No DOM or player access here so vitest can cover it.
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

// The source to load for a stream pick: the chosen stream's own src when it
// names one, otherwise the item source (`fallbackSrc`, the default stream).
export function srcForStreamId(
    streams: StreamChoice[],
    id: string | null,
    fallbackSrc: string,
): string {
    if (id === null) {
        return fallbackSrc;
    }
    const match = streams.find((stream) => stream.id === id) ?? null;
    return match && match.src !== '' ? match.src : fallbackSrc;
}

// True when every stream carries its own distinct source and the streams span
// more than one height: a per-quality ladder the menu offers as picks and the
// player loads directly, instead of pinning a rendition inside one master.
export function separateStreamSources(streams: StreamChoice[]): boolean {
    if (streams.length < 2 || streams.some((stream) => stream.src === '')) {
        return false;
    }
    const srcs = new Set(streams.map((stream) => stream.src));
    const heights = new Set(
        streams.map((stream) => stream.height).filter((height) => height !== null),
    );
    return srcs.size === streams.length && heights.size > 1;
}

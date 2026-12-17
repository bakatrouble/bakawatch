// The caption rows of the track menu: the engine's text tracks, the room's styled (ASS/SSA)
// tracks and the image subtitles the player cannot show. Pure: the menu reads the player store
// and passes the lists in, so the rows can be tested without a DOM.
import type { CaptionMenuState } from './caption-format';
import { engineLabelOf, isAssFormat, trackForEngineLabel } from './caption-selection';
import type { CaptionChoice } from './media-choices';

export interface MenuEntry {
    id: string;
    label: string;
    language: string | null;
    badge: string | null;
    kind: string | null;
    // Listed but not selectable (image subtitles the player cannot show).
    disabled: boolean;
    note: string | null;
    // A styled (ASS/SSA) track: drawn by the overlay, picked through the room.
    styled?: boolean;
}

// One text track as the engine lists it.
export interface EngineTextTrack {
    id: string;
    label: string;
    language?: string | null;
    kind: string;
}

export const UNAVAILABLE_NOTE = 'image subtitles not supported';

// The CC or SUB tag of a row whose server name is shared with another row; none otherwise.
export function captionBadge(
    counts: ReadonlyMap<string, number>,
    label: string,
    kind: string | null,
): string | null {
    if ((counts.get(label) ?? 0) <= 1) {
        return null;
    }
    return kind === 'captions' ? 'CC' : 'SUB';
}

// The name the server gave a row's engine label (the label itself when unlisted).
export function serverNameOf(engineLabel: string, captions: readonly CaptionChoice[]): string {
    return trackForEngineLabel(engineLabel, captions)?.label ?? engineLabel;
}

// Rows: Off, the engine's text tracks, the styled tracks, then the unavailable labels (disabled).
// Rows carry unique engine labels, so the CC/SUB badge counts the names the server gave: it still
// tags tracks the server named alike.
export function textMenuEntries(input: {
    offId: string;
    tracks: readonly EngineTextTrack[];
    menu: CaptionMenuState;
    unavailable: readonly string[];
}): MenuEntry[] {
    const { menu, offId, tracks, unavailable } = input;
    const styled = menu.tracks.filter((track) => isAssFormat(track.format));
    const counts = new Map<string, number>();
    const rowLabels = [
        ...tracks.map((track) => track.label),
        ...styled.map((track) => engineLabelOf(track, menu.tracks)),
    ];
    for (const label of rowLabels) {
        const name = serverNameOf(label, menu.tracks);
        counts.set(name, (counts.get(name) ?? 0) + 1);
    }
    return [
        {
            badge: null,
            disabled: false,
            id: offId,
            kind: null,
            label: 'Off',
            language: null,
            note: null,
        },
        ...tracks.map((track) => ({
            badge: captionBadge(counts, serverNameOf(track.label, menu.tracks), track.kind),
            disabled: false,
            id: track.id,
            kind: track.kind,
            label: track.label,
            language: track.language ?? null,
            note: null,
        })),
        ...styled.map((track) => ({
            badge: captionBadge(counts, track.label, track.kind),
            disabled: false,
            id: track.id,
            kind: track.kind,
            label: engineLabelOf(track, menu.tracks),
            language: track.language ?? null,
            note: null,
            styled: true,
        })),
        ...unavailable.map((label, position) => ({
            badge: null,
            disabled: true,
            id: `unavailable-${position}`,
            kind: null,
            label,
            language: null,
            note: UNAVAILABLE_NOTE,
        })),
    ];
}

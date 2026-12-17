// Subtitle state for one item: three states — no choice yet (the item's
// default track, as before), explicitly off, or one chosen track — plus the
// device-level on/off + preferred language. Pure helpers shared by the video
// player (what the engine should show) and the preferences composable (what
// the viewer keeps); the views only render from them.
import type { CaptionChoice } from './media-choices';

// What the player renders: a per-item decision, never "on" — turning
// subtitles on resolves to a track (or to the default when none exists).
export type CaptionSelection =
    | { kind: 'default' }
    | { kind: 'off' }
    | { kind: 'track'; id: string };

// What a control-bar pick asks for. Tracks are named by their engine label
// (see engineLabels): the engine only knows labels, so that label must be
// unique per track, and the composable maps it back to the app's track id.
export type CaptionPick = { kind: 'off' } | { kind: 'on' } | { kind: 'track'; label: string };

export const DEFAULT_CAPTION_SELECTION: CaptionSelection = { kind: 'default' };
export const CAPTIONS_OFF_SELECTION: CaptionSelection = { kind: 'off' };

// Styled subtitle formats: the overlay renders them, the native engine cannot.
export function isAssFormat(format: string): boolean {
    return format === 'ass' || format === 'ssa';
}

function defaultCaptionTrack(tracks: readonly CaptionChoice[]): CaptionChoice | null {
    return tracks.find((track) => track.isDefault) ?? tracks[0] ?? null;
}

function languageBase(tag: string): string {
    return tag.trim().toLowerCase().split(/[-_]/)[0] ?? '';
}

// BCP-47 tags match exactly or on the base subtag (`en` ≈ `en-US`), the same
// leniency the resolver uses for language comparisons.
export function sameLanguage(left: string, right: string): boolean {
    const a = left.trim().toLowerCase();
    const b = right.trim().toLowerCase();
    return a !== '' && b !== '' && (a === b || languageBase(a) === languageBase(b));
}

// A stored preferred language names a track by its language; a track without
// one was remembered by label instead.
function matchesPreferredLanguage(track: CaptionChoice, preferred: string): boolean {
    const language = track.language?.trim() ?? '';
    if (language !== '') {
        return sameLanguage(language, preferred);
    }
    return track.label.trim().toLowerCase() === preferred.trim().toLowerCase();
}

// The device-level state for an item without a per-item choice: off stays
// off; on takes the preferred language, then the item's default track, then
// the first track. No stored state keeps today's behaviour (no choice yet).
// `index` is the viewer's place among the tracks of their language (see
// languageOrdinal): with several in that language, the same one comes back.
export function captionSelectionForDevice(
    enabled: 'on' | 'off' | null,
    language: string | null,
    tracks: readonly CaptionChoice[],
    index: number | null = null,
): CaptionSelection {
    if (enabled === 'off') {
        return CAPTIONS_OFF_SELECTION;
    }
    if (enabled !== 'on') {
        return DEFAULT_CAPTION_SELECTION;
    }
    const matches =
        language !== null
            ? tracks.filter((track) => matchesPreferredLanguage(track, language))
            : [];
    const preferred = matches[index ?? 0] ?? matches[0] ?? null;
    const track = preferred ?? defaultCaptionTrack(tracks);
    return track === null ? DEFAULT_CAPTION_SELECTION : { id: track.id, kind: 'track' };
}

/** The track's place among the tracks of its language (0 first), or -1 when it is not listed. */
export function languageOrdinal(track: CaptionChoice, tracks: readonly CaptionChoice[]): number {
    const language = captionLanguageForTrack(track);
    return tracks
        .filter((entry) => matchesPreferredLanguage(entry, language))
        .findIndex((entry) => entry.id === track.id);
}

// The label the engine knows each track by, keyed by track id. The engine
// (and the skin's track rows) identify a track only by label, so two tracks
// with one label would be indistinguishable. The server names tracks by
// language or language name, and yt-dlp can name two codes alike, so the
// second and later duplicates get ` #n` (n counts from 2), the same rule the
// Jellyfin list applies. Labels are unique across all tracks of the item,
// styled ones included, and a suffix never reuses another track's label.
export function engineLabels(tracks: readonly CaptionChoice[]): Map<string, string> {
    const reserved = new Set(tracks.map((track) => track.label));
    const assigned = new Set<string>();
    const seen = new Map<string, number>();
    const labels = new Map<string, string>();
    for (const { id, label } of tracks) {
        const count = (seen.get(label) ?? 0) + 1;
        seen.set(label, count);
        const unique =
            count > 1
                ? suffixedLabel(label, count, (name) => reserved.has(name) || assigned.has(name))
                : label;
        assigned.add(unique);
        labels.set(id, unique);
    }
    return labels;
}

// `label #n` for the first n from `from` that `taken` does not refuse.
function suffixedLabel(label: string, from: number, taken: (name: string) => boolean): string {
    let number = from;
    while (taken(`${label} #${number}`)) {
        number += 1;
    }
    return `${label} #${number}`;
}

// The engine label of one track of the item (its own label when unlisted).
export function engineLabelOf(track: CaptionChoice, tracks: readonly CaptionChoice[]): string {
    return engineLabels(tracks).get(track.id) ?? track.label;
}

// The track the engine label names, or null when no track of the item has it.
export function trackForEngineLabel(
    label: string,
    tracks: readonly CaptionChoice[],
): CaptionChoice | null {
    const labels = engineLabels(tracks);
    return tracks.find((track) => labels.get(track.id) === label) ?? null;
}

// The engine label a selection shows, or null when captions are off.
export function captionLabelForSelection(
    selection: CaptionSelection,
    tracks: readonly CaptionChoice[],
): string | null {
    if (selection.kind === 'off') {
        return null;
    }
    if (selection.kind === 'track') {
        const track = tracks.find((entry) => entry.id === selection.id);
        return track ? engineLabelOf(track, tracks) : null;
    }
    const fallback = defaultCaptionTrack(tracks);
    return fallback ? engineLabelOf(fallback, tracks) : null;
}

// The styled (ASS/SSA) track the selection shows, which the overlay renders;
// null when captions are off or the selection names a WebVTT track.
export function assCaptionForSelection(
    selection: CaptionSelection,
    tracks: readonly CaptionChoice[],
): CaptionChoice | null {
    return assCaptionForLabel(captionLabelForSelection(selection, tracks), tracks);
}

// The styled track with this engine label, or null (no label, or a WebVTT track).
export function assCaptionForLabel(
    label: string | null,
    tracks: readonly CaptionChoice[],
): CaptionChoice | null {
    if (label === null) {
        return null;
    }
    const track = trackForEngineLabel(label, tracks);
    return track !== null && isAssFormat(track.format) ? track : null;
}

// The language a user's track pick records: the BCP-47 tag, or the label
// when the track has none.
export function captionLanguageForTrack(track: CaptionChoice): string {
    const language = track.language?.trim() ?? '';
    return language !== '' ? language : track.label;
}

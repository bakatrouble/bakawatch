// Converges the engine's text-track selection to the app's three-state caption choice: off clears
// the managed track, a track replaces it. Pure over the engine's track list, so the rules are
// tested without a player.
import { guarded } from '@bakawatch/shared/utils/guard.ts';
import type { selectTextTrack } from '@videojs/html';

export type CaptionState = NonNullable<ReturnType<typeof selectTextTrack>>;
export type CaptionTrackList = CaptionState['textTrackList'];
export type CaptionTrack = CaptionTrackList[number];

export function isCaptionTrack(track: { kind: string }): boolean {
    return track.kind === 'captions' || track.kind === 'subtitles';
}

function findShowingCaption(tracks: CaptionTrackList, managed: Set<string>): CaptionTrack | null {
    return (
        tracks.find(
            (track) =>
                isCaptionTrack(track) && track.mode === 'showing' && managed.has(track.label),
        ) ?? null
    );
}

function findCaptionByLabel(tracks: CaptionTrackList, label: string): CaptionTrack | null {
    return tracks.find((track) => isCaptionTrack(track) && track.label === label) ?? null;
}

function applyCaptionSelection(
    state: CaptionState,
    showing: CaptionTrack | null,
    entry: CaptionTrack | null,
): void {
    guarded(
        '[video-player] applying caption selection failed',
        () => {
            if (showing !== null) {
                // Replace the wrong managed track, or clear it when off.
                state.selectSubtitlesTrack(entry ? entry.id : null);
            } else if (entry) {
                state.selectSubtitlesTrack(entry.id);
            }
            // Otherwise the wanted track has no entry yet; the next store update retries.
        },
        undefined,
    );
}

// Server caption tracks render as track children; selection flips the showing track through the
// store. In-manifest tracks the server did not list are left alone, and a wanted track with no
// engine entry yet (cross-origin skipped, or cues still loading) waits for the next store update.
// Picks from the skin are reported to the views separately (caption picks), so nothing here needs
// to guess user intent.
export function convergeCaptionSelection(
    state: CaptionState,
    managed: Set<string>,
    wanted: string | null,
): void {
    const showing = findShowingCaption(state.textTrackList, managed);
    if (wanted === (showing?.label ?? null)) {
        return;
    }
    const entry = wanted === null ? null : findCaptionByLabel(state.textTrackList, wanted);
    applyCaptionSelection(state, showing, entry);
}

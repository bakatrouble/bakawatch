// Search filter for the audio/caption track menus (SYNC-154/156).
// Pure helper (vitest-covered): matches against the display label and the
// language code, case-insensitive. An empty query keeps every track.
export interface FilterableTrack {
    label: string;
    language: string | null;
}

// Tracks whose label or language code contains the trimmed query.
export function filterTracks<T extends FilterableTrack>(tracks: T[], query: string): T[] {
    const needle = query.trim().toLowerCase();
    if (needle === '') {
        return [...tracks];
    }
    return tracks.filter((track) => {
        if (track.label.toLowerCase().includes(needle)) {
            return true;
        }
        const code = (track.language ?? '').trim().toLowerCase();
        return code !== '' && code.includes(needle);
    });
}

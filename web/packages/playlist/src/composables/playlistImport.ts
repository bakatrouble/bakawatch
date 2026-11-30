// Playlist-import helpers: playlist-link detection plus the pure
// checkbox selection state used by the import dialog (PlaylistImportDialog.vue).
interface ImportableEntry {
    entryId: string;
    duplicate: boolean;
    unavailable: string | null;
}

// The server's playlist:preview accepts any public http(s) URL, so there is
// no host allowlist to mirror on the client. A bare video URL is added as a
// single item; a URL carrying a `list=` query parameter (YouTube playlists
// and anything else the server can enumerate) routes to preview instead.
function parseUrl(raw: string): URL | null {
    try {
        return new URL(raw);
    } catch {
        return null;
    }
}

export function isPlaylistLink(raw: string): boolean {
    const text = raw.trim();
    if (text === '') {
        return false;
    }
    const url = parseUrl(text);
    if (!url) {
        return false;
    }
    if (url.protocol !== 'http:' && url.protocol !== 'https:') {
        return false;
    }
    return (url.searchParams.get('list') ?? '').trim() !== '';
}

// Every entry that can be imported: not already in the playlist and with no
// unavailability reason. A fresh preview checks all of these by default.
export function selectableEntryIds(entries: ImportableEntry[]): string[] {
    return entries
        .filter((entry) => !entry.duplicate && entry.unavailable === null)
        .map((entry) => entry.entryId);
}

export function toggleSelected(selected: string[], entryId: string, checked: boolean): string[] {
    if (checked) {
        return selected.includes(entryId) ? selected : [...selected, entryId];
    }
    return selected.filter((id) => id !== entryId);
}

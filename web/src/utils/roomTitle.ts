// Room display title (SYNC-150): the display name when it is non-blank,
// otherwise the slug. The slug stays the room id, the URL, and the
// telemetry key; this helper only decides what the UI shows.
export function roomTitle(slug: string, displayName: string | null | undefined): string {
    const name = (displayName ?? '').trim();
    return name === '' ? slug : name;
}

// Media author for the room header: the trimmed author name, or null when
// there is none (the header then shows the room title only).
export function headerAuthor(author: string | null | undefined): string | null {
    const name = (author ?? '').trim();
    return name === '' ? null : name;
}

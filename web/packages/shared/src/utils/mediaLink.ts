// Link to a media item's original page. Only an http(s) source URL, the URL the
// user added, gets a link. Local files have no source, and the playable URL
// (a share or relay URL) is never an original, so both return null.
function parseUrl(url: string): URL | null {
    try {
        return new URL(url);
    } catch {
        return null;
    }
}

export function originalMediaLink(sourceUrl: string | null | undefined): string | null {
    const url = (sourceUrl ?? '').trim();
    if (url === '') {
        return null;
    }
    const parsed = parseUrl(url);
    if (!parsed) {
        return null;
    }
    return parsed.protocol === 'http:' || parsed.protocol === 'https:' ? url : null;
}

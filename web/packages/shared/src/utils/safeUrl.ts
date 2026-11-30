// Returns the URL only when it is an absolute http(s) URL, otherwise undefined.
// Use at an `href` sink so a javascript: or other non-web scheme never reaches
// the DOM, even when the caller's value was not validated upstream.
function parseUrl(url: string): URL | null {
    try {
        return new URL(url);
    } catch {
        return null;
    }
}

export function safeUrl(url: string | null | undefined): string | undefined {
    if (url === null || url === undefined || url === '') {
        return undefined;
    }
    const parsed = parseUrl(url);
    if (!parsed) {
        return undefined;
    }
    return parsed.protocol === 'http:' || parsed.protocol === 'https:' ? url : undefined;
}

// Anonymous identity: the userId + userSecret pair the server verifies for
// anonymous room ownership (the secret is stored server-side only as a hash).
//
// The pair is held in memory for this page load only. It is never written to
// localStorage or any other browser storage: a script-readable copy of the
// ownership secret is what a stored-XSS payload would steal. The cost is that
// a reload mints a new identity; see docs/architecture/web/logic/realtime.md.

export interface AnonymousIdentity {
    uid: string;
    secret: string;
}

let current: AnonymousIdentity | null = null;

function randomSecret(): string {
    const bytes = new Uint8Array(24);
    crypto.getRandomValues(bytes);
    let binary = '';
    for (const byte of bytes) {
        binary += String.fromCharCode(byte);
    }
    return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

// Return this page load's anonymous identity, creating it on first use.
export function ensureAnonymousIdentity(): AnonymousIdentity {
    if (current === null) {
        current = { secret: randomSecret(), uid: crypto.randomUUID() };
    }
    return { ...current };
}

// Read this page load's anonymous identity without creating one (null when
// none was made). REST playlist calls attach it the same way room:join does;
// logged-in callers have no pair and use the session cookie.
export function readAnonymousIdentity(): AnonymousIdentity | null {
    return current === null ? null : { ...current };
}

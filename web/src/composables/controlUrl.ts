// Control-page URL for a room. Anonymous owners and moderators get the
// identity pair in the hash (`#uid=&secret=`), which is never sent to the
// server. Logged-in users get the bare URL; their session cookie identifies
// them there.
import { ensureAnonymousIdentity } from '../realtime/ws';

export function controlUrlFor(roomId: string, loggedIn: boolean): string {
    const base = `${window.location.origin}/room/${roomId}/control`;
    if (loggedIn) {
        return base;
    }
    const identity = ensureAnonymousIdentity();
    const params = new URLSearchParams({ uid: identity.uid, secret: identity.secret });
    return `${base}#${params.toString()}`;
}

// Identity handover for /player and /control (PLAN §2.1, §5): the
// anonymous `userId` + `userSecret` pair travels in the URL hash
// (`#uid=&secret=`), never in the query string, and is stripped from the
// address bar with history.replaceState right after reading so a later
// reload, share, or pasted URL carries no secret. The pair is only ever
// sent inside the room:join message body.
export interface HashIdentity {
    uid: string | null;
    secret: string | null;
}

function nonEmpty(value: string | null): string | null {
    return typeof value === 'string' && value.length > 0 ? value : null;
}

export function readHashIdentity(): HashIdentity {
    const raw = window.location.hash.startsWith('#')
        ? window.location.hash.slice(1)
        : window.location.hash;
    const params = new URLSearchParams(raw);
    const identity = { uid: nonEmpty(params.get('uid')), secret: nonEmpty(params.get('secret')) };
    window.history.replaceState(null, '', window.location.pathname + window.location.search);
    return identity;
}

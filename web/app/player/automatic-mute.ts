// Mutes the browser makes by itself (the muted autoplay retry). The saved volume
// prefs skip the one volumechange such a mute causes, so the viewer's own choice
// is never overwritten by it.

const pending = new WeakSet<object>();

/** Marks the next volumechange of `media` as automatic. */
export function markAutomaticMute(media: object): void {
    pending.add(media);
}

/** True once for a marked element: the caller then skips saving that change. */
export function consumeAutomaticMute(media: object): boolean {
    return pending.delete(media);
}

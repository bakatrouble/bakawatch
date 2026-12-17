// Pure helpers of the room page: the browser-kept identity pair an anonymous viewer sends with
// room requests, and the room's items shaped as the playlist's snapshot rows.
import type { AnonymousRoomPair } from '@bakawatch/api/http/rooms.ts';
import type { PlaylistSnapshotItem } from '@bakawatch/playlist/composables/usePlaylist.ts';

export interface RoomIdentity {
    uid: string;
    secret: string;
}

/**
 * The pair an anonymous viewer sends with room requests, or null. Logged-in users send nothing,
 * and a stored identity that belongs to someone else sends nothing either.
 */
export function anonymousPairFor(
    status: string,
    selfUid: string | null,
    ensure: () => RoomIdentity,
): AnonymousRoomPair | null {
    if (status !== 'anonymous' || selfUid === null) {
        return null;
    }
    const identity = ensure();
    if (identity.uid !== selfUid) {
        return null;
    }
    return { userId: identity.uid, userSecret: identity.secret };
}

export interface RoomItemLike {
    id: string;
    isLive: boolean;
    name: string;
}

/** The room's items as playlist rows, for the feed before the playlist snapshot arrives. */
export function roomItemsAsSnapshot(items: readonly RoomItemLike[]): PlaylistSnapshotItem[] {
    return items.map((item) => ({
        author: null,
        chapters: [],
        id: item.id,
        ingestError: null,
        ingestStatus: 'ready',
        isLive: item.isLive,
        mimeType: null,
        name: item.name,
        playableUrl: '',
        sourceUrl: '',
        sponsorSegments: [],
        thumbnailUrl: null,
    }));
}

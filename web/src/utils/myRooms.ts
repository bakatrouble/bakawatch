// My rooms card helpers (SYNC-167): split rows into the Permanent and
// Temporary sections (order preserved) and read the 'Currently playing'
// label from the row's current item.
import type { MyRoomRow } from '../api/http/rooms';

export interface PartitionedRooms {
    permanent: MyRoomRow[];
    temporary: MyRoomRow[];
}

// Split rows by permanence, preserving the server (newest-first) order in
// each section. There is no permanent-room limit: every owned room shows.
export function partitionRooms(rooms: MyRoomRow[]): PartitionedRooms {
    const permanent: MyRoomRow[] = [];
    const temporary: MyRoomRow[] = [];
    for (const room of rooms) {
        if (room.permanent) {
            permanent.push(room);
        } else {
            temporary.push(room);
        }
    }
    return { permanent, temporary };
}

// The 'Currently playing' label: the current item name (the server falls
// back to the item URL when it has no name), null when nothing is queued.
export function currentlyPlaying(room: MyRoomRow): string | null {
    const name = room.currentItem?.name.trim() ?? '';
    return name === '' ? null : name;
}

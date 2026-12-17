// Slug rename for every room surface (room, player, embed, control). The
// server announces a rename on the old slug's channel: the socket re-joins
// under the new id and the URL follows, so the page's roomId computed (read
// by every send) moves with the route. The REST rename answer uses the same
// move through the returned `moveTo`.

import type { RoomSocket, WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { unwrapPayload } from '@bakawatch/playlist/composables/playlistMessages.ts';
import type { Router } from 'vue-router';

interface RoomRenameOptions {
    socket: RoomSocket;
    router: Router;
    // Name of the page's route; the URL is rebuilt with the new room id.
    routeName: string;
    // Runs before the socket and the URL move: the page's own room state.
    beforeMove?: (nextId: string) => void;
}

export function useRoomRename(options: RoomRenameOptions): { moveTo: (nextId: string) => void } {
    const { socket, router, routeName, beforeMove } = options;

    function moveTo(nextId: string): void {
        beforeMove?.(nextId);
        socket.rejoin(nextId);
        router
            .replace({
                name: routeName,
                params: { id: nextId },
                query: router.currentRoute.value.query,
            })
            .catch((error: unknown) => {
                console.error(
                    `[bakawatch] room rename: could not move the URL to ${nextId}`,
                    error,
                );
            });
    }

    socket.on('room:renamed', (message: WireMessage) => {
        const next = unwrapPayload(message).nextRoomId;
        if (typeof next !== 'string' || next === '') {
            console.error('[bakawatch] room:renamed frame without a nextRoomId', message);
            return;
        }
        moveTo(next);
    });

    return { moveTo };
}

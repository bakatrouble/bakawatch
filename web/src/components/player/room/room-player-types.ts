// The room player's exposed API and events, shared by the component and the
// composables that hold its synchronisation and media-event logic.
import type { LocalPlayback, PresenceSnapshot, SyncAction } from '../../../player/sync';

export interface RoomPlayerApi {
    applyActions: (actions: SyncAction[]) => void;
    getLocalState: () => LocalPlayback | null;
    getPresenceState: () => PresenceSnapshot | null;
    getMediaElement: () => HTMLVideoElement | null;
}

export type RoomPlayerEcho = 'play' | 'pause';

export interface RoomPlayerEmits {
    (e: 'ready'): void;
    (e: 'local-play'): void;
    (e: 'local-pause'): void;
    (e: 'local-seek', positionSec: number): void;
    // A viewer's seek while scrubbing (throttled); the YouTube path
    // reports it, like the HTML path.
    (e: 'local-seek-progress', positionSec: number): void;
    (e: 'local-ended', itemId: string): void;
    (e: 'presence-change'): void;
    (e: 'seek-preview', active: boolean, targetMs: number | null): void;
    // This viewer's shared pointer (SYNC-270): normalized x/y in the picture rect.
    (e: 'cursor-point', active: boolean, x?: number, y?: number): void;
    (e: 'stream-change', id: string | null): void;
    // Item write-backs (SYNC-300): the item the player plays, then its failure,
    // duration or title.
    (e: 'item-error', itemId: string, message: string): void;
    (e: 'item-duration', itemId: string, secs: number): void;
    (e: 'item-title', itemId: string, title: string): void;
}

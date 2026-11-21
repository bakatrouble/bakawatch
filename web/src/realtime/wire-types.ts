// Wire types taken from the generated client. The template exports only named message types and
// inlines enum and object schemas, so the shared pieces are derived from the message they appear in.
import type { PresenceBatchMessage } from './generated/client';

// Room role: the participant snapshots carry one of these per user id. Kept
// local (not derived from a message) since participant roles now change over
// REST (`PUT /api/rooms/{id}/participants/{userId}/role`).
export type RoomRole = 'owner' | 'moderator' | 'guest';
export type PresenceEntry = PresenceBatchMessage['payload']['entries'][number];
export type PresenceBatchBody = PresenceBatchMessage['payload'];

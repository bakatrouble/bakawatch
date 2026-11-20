// Wire types taken from the generated client. The template exports only named message types and
// inlines enum and object schemas, so the shared pieces are derived from the message they appear in.
import type { ParticipantRoleUpdateMessage, PresenceBatchMessage } from './generated/client';

export type RoomRole = NonNullable<ParticipantRoleUpdateMessage['role']>;
export type PresenceEntry = PresenceBatchMessage['payload']['entries'][number];
export type PresenceBatchBody = PresenceBatchMessage['payload'];

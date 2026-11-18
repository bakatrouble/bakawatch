
interface RoomJoin {
  'avatarStyle'?: string | null;
  'initialMediaUrl'?: string | null;
  'joinPassword'?: string | null;
  'requestId'?: string | null;
  'roomId': string;
  'sessionKind'?: 'room' | 'player' | 'control' | 'embed';
  'skipDefaultMedia'?: boolean;
  'sourceUserId'?: string | null;
  'type': 'room:join';
  'userId'?: string | null;
  'userSecret': string;
  'username'?: string | null;
  'additionalProperties'?: Map<string, any>;
}
export type { RoomJoin };
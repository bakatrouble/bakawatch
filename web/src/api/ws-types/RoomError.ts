
interface RoomError {
  'code': string;
  'message': string;
  'requestId'?: string | null;
  'roomId'?: string | null;
  'sourceUserId'?: string | null;
  'type': 'room:error';
  'additionalProperties'?: Map<string, any>;
}
export type { RoomError };
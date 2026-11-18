import {RoomRole} from './RoomRole';
interface ParticipantView {
  'role': RoomRole;
  'userId': string;
  'username'?: string | null;
  'additionalProperties'?: Map<string, any>;
}
export type { ParticipantView };
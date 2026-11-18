import {ParticipantView} from './ParticipantView';
import {PlaylistItemView} from './PlaylistItemView';
interface RoomSnapshot {
  'participants': ParticipantView[];
  'playlist': PlaylistItemView[];
  'requestId'?: string | null;
  'revision': number;
  'roomId': string;
  'sourceUserId'?: string | null;
  'type': 'room:snapshot';
  'additionalProperties'?: Map<string, any>;
}
export type { RoomSnapshot };
import {RoomJoin} from './RoomJoin';
import {RoomSnapshot} from './RoomSnapshot';
import {PresenceBatch} from './PresenceBatch';
import {RoomError} from './RoomError';
type WsMessage = RoomJoin | RoomSnapshot | PresenceBatch | RoomError;
export type { WsMessage };
import {PresenceEntry} from './PresenceEntry';
interface PresenceBatch {
  'entries': PresenceEntry[];
  'requestId'?: string | null;
  'roomId': string;
  'serverTimeMs': number;
  'sourceUserId'?: string | null;
  'type': 'presence:batch';
  'additionalProperties'?: Map<string, any>;
}
export type { PresenceBatch };
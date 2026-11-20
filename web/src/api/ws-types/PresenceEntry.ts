
interface PresenceEntry {
  'connectedAt': number;
  'currentTimeMs': number;
  'error'?: string | null;
  'loading': boolean;
  'paused': boolean;
  'role': string;
  'updatedAt': number;
  'userId': string;
  'username'?: string | null;
  'additionalProperties'?: Map<string, any>;
}
export type { PresenceEntry };
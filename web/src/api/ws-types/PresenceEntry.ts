
interface PresenceEntry {
  'currentTimeMs': number;
  'loading'?: boolean;
  'paused': boolean;
  'userId': string;
  'additionalProperties'?: Map<string, any>;
}
export type { PresenceEntry };

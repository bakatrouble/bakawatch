import {IngestStatus} from './IngestStatus';
import {PlaybackMode} from './PlaybackMode';
import {SourceKind} from './SourceKind';
interface PlaylistItemView {
  'id': string;
  'ingestStatus': IngestStatus;
  'isLive'?: boolean | null;
  'name': string;
  'playbackMode': PlaybackMode;
  'sourceKind': SourceKind;
  'additionalProperties'?: Map<string, any>;
}
export type { PlaylistItemView };
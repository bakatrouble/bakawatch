// Trace spans for media-element failures and retries. The log records from
// events.ts already carry these; the span adds one trace per failure so a
// failed load can be found next to the room's other traces. Same
// redaction rules as events.ts: room ids raw, numbers rounded, no URLs.
import { recordTelemetrySpan } from './gate';

export type MediaSpanName = 'player.media-error' | 'player.media-retry';

/** One media span: the failure (or retry) with its code and a rounded position. */
export function recordMediaSpan(
    name: MediaSpanName,
    attributes: Record<string, string | number | boolean>,
    failed: boolean,
): void {
    recordTelemetrySpan(name, attributes, failed);
}

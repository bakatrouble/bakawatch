// Trace spans for media-element failures and retries. The log records from
// events.ts already carry these; the span adds one trace per failure so a
// failed load can be found in Tempo next to the room's other traces. Same
// redaction rules as events.ts: room ids raw, numbers rounded, no URLs.
import { SpanStatusCode, trace } from '@opentelemetry/api';

// Same service name as browser.ts (its reportError spans use it).
const TRACER_NAME = 'bakawatch-web';

export type MediaSpanName = 'player.media-error' | 'player.media-retry';

/** One media span: the failure (or retry) with its code and a rounded position. */
export function recordMediaSpan(
    name: MediaSpanName,
    attributes: Record<string, string | number | boolean>,
    failed: boolean,
): void {
    try {
        const span = trace.getTracer(TRACER_NAME).startSpan(name);
        for (const [key, value] of Object.entries(attributes)) {
            span.setAttribute(key, value);
        }
        if (failed) {
            span.setStatus({ code: SpanStatusCode.ERROR, message: name });
        }
        span.end();
    } catch {
        // Telemetry must never break playback.
    }
}

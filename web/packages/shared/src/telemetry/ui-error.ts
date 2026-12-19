// Errors shown to the viewer: each one gets a span (so it can be found next to
// the room's other traces) and a console.error line that names the trace id,
// so a screenshot of the console is enough to find the matching trace.
import { recordTelemetrySpan } from './gate';
import { redactText } from './redact';

const INVALID_TRACE_ID = '00000000000000000000000000000000';

/**
 * Record a displayed error and log it with its trace id. Returns the trace id,
 * or the all-zero id when telemetry has not started.
 */
export function reportUiError(source: string, message: string): string {
    const safeMessage = redactText(message);
    const traceId =
        recordTelemetrySpan(
            'ui.error',
            { 'ui.error.message': safeMessage, 'ui.error.source': source },
            true,
        ) ?? INVALID_TRACE_ID;
    console.error(`[bakawatch] ${source}: ${safeMessage} (trace ${traceId})`);
    return traceId;
}

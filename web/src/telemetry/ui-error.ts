// Errors shown to the viewer: each one gets a span (so it can be found in
// Tempo) and a console.error line that names the trace id, so a screenshot of
// the console is enough to find the matching trace.
import { SpanStatusCode, trace } from '@opentelemetry/api';
import { redactText } from './redact';

// Same service name as browser.ts and media-span.ts.
const TRACER_NAME = 'bakawatch-web';
const INVALID_TRACE_ID = '00000000000000000000000000000000';

/**
 * Record a displayed error and log it with its trace id. Returns the trace id,
 * or the all-zero id when no telemetry provider is installed.
 */
export function reportUiError(source: string, message: string): string {
    const safeMessage = redactText(message);
    let traceId = INVALID_TRACE_ID;
    try {
        const span = trace.getTracer(TRACER_NAME).startSpan('ui.error');
        span.setAttribute('ui.error.source', source);
        span.setAttribute('ui.error.message', safeMessage);
        span.setStatus({ code: SpanStatusCode.ERROR, message: safeMessage });
        traceId = span.spanContext().traceId;
        span.end();
    } catch {
        // Telemetry must never break the page.
    }
    console.error(`[bakawatch] ${source}: ${safeMessage} (trace ${traceId})`);
    return traceId;
}

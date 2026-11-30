// Errors shown to the viewer: each one gets a span (so it can be found in
// Tempo) and a console.error line that names the trace id, so a screenshot of
// the console is enough to find the matching trace.
import { SpanStatusCode, trace } from '@opentelemetry/api';

import { redactText } from './redact';

// Same service name as browser.ts and media-span.ts.
const TRACER_NAME = 'bakawatch-web';
const INVALID_TRACE_ID = '00000000000000000000000000000000';

function recordUiErrorSpan(source: string, message: string): string {
    try {
        const span = trace.getTracer(TRACER_NAME).startSpan('ui.error');
        span.setAttribute('ui.error.source', source);
        span.setAttribute('ui.error.message', message);
        span.setStatus({ code: SpanStatusCode.ERROR, message });
        const { traceId } = span.spanContext();
        span.end();
        return traceId;
    } catch {
        // Telemetry must never break the page.
        return INVALID_TRACE_ID;
    }
}

/**
 * Record a displayed error and log it with its trace id. Returns the trace id,
 * or the all-zero id when no telemetry provider is installed.
 */
export function reportUiError(source: string, message: string): string {
    const safeMessage = redactText(message);
    const traceId = recordUiErrorSpan(source, safeMessage);
    console.error(`[bakawatch] ${source}: ${safeMessage} (trace ${traceId})`);
    return traceId;
}

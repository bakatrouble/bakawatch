/**
 * Browser telemetry: OpenTelemetry traces and logs shipped to
 * SigNoz through the backend's same-origin OTLP proxy.
 *
 * - Traces: WebTracerProvider + BatchSpanProcessor + OTLP/HTTP exporter at
 *   `<origin>/api/otlp/v1/traces`
 * - Logs: LoggerProvider + BatchLogRecordProcessor + OTLP/HTTP exporter at
 *   `<origin>/api/otlp/v1/logs`
 * - Instrumentations: document load, fetch (same-origin `/api/` only).
 *   WebSocket frames are intentionally not instrumented in this change.
 * - Enabled only in production builds or when `VITE_OTEL=1`.
 * - Log verbosity: `VITE_OTEL_LEVEL=debug` enables debug-level event logs
 *   (sync decisions, seek-preview transitions, presence/ preference cadence);
 *   the default (`info` or unset) ships info and above only.
 * - A 404 from the proxy (telemetry off on the server) disables exporting
 *   silently: no console spam, no retries.
 */

import { type Logger, SeverityNumber, SpanStatusCode, logs, trace } from '@opentelemetry/api';
import { DocumentLoadInstrumentation } from '@opentelemetry/browser-instrumentation/experimental/document-load';
import { FetchInstrumentation } from '@opentelemetry/browser-instrumentation/experimental/fetch';
import { ZoneContextManager } from '@opentelemetry/context-zone';
import { type ExportResult, ExportResultCode } from '@opentelemetry/core';
import { OTLPLogExporter } from '@opentelemetry/exporter-logs-otlp-http';
import { OTLPTraceExporter } from '@opentelemetry/exporter-trace-otlp-http';
import { resourceFromAttributes } from '@opentelemetry/resources';
import {
    BatchLogRecordProcessor,
    type LogRecordExporter,
    LoggerProvider,
    type ReadableLogRecord,
} from '@opentelemetry/sdk-logs';
import {
    BatchSpanProcessor,
    type ReadableSpan,
    type SpanExporter,
    WebTracerProvider,
} from '@opentelemetry/sdk-trace-web';
import { useEventListener } from '@vueuse/core';

import { type TelemetryLevel, isTelemetryEnabled, setTelemetryEmitter } from './gate';
import { redactText, sanitizeAttributes, stripQuery } from './redact';

const SERVICE_NAME = 'bakawatch-web';
// No service.version: package.json is an unreleased 0.0.0 placeholder and the
// repo has no vite define or import.meta.env version wiring, so the version is
// omitted rather than shipping a misleading value.
const TRACES_PATH = '/api/otlp/v1/traces';
const LOGS_PATH = '/api/otlp/v1/logs';
const API_PATH_PATTERN = /\/api\//;
const OTLP_PROXY_PATTERN = /\/api\/otlp\//;

let started = false;
let appLogger: Logger | undefined = undefined;

function isNotFoundError(error: unknown): boolean {
    if (typeof error === 'object' && error !== null) {
        const record = error as { code?: unknown; message?: unknown };
        if (record.code === 404) {
            return true;
        }
        if (typeof record.message === 'string' && record.message.includes('404')) {
            return true;
        }
    }
    return false;
}

type ExportCallback = (result: ExportResult) => void;

/**
 * Wraps an OTLP exporter so a 404 from the proxy (telemetry disabled on the
 * server) permanently and silently disables that signal. Later exports resolve
 * successfully without touching the network, so the batch processors stay
 * quiet instead of retrying forever.
 */
class SilencingSpanExporter implements SpanExporter {
    private disabled = false;
    private readonly inner: SpanExporter;

    constructor(inner: SpanExporter) {
        this.inner = inner;
    }

    export(spans: ReadableSpan[], resultCallback: ExportCallback): void {
        if (this.disabled) {
            resultCallback({ code: ExportResultCode.SUCCESS });
            return;
        }
        this.inner.export(spans, (result) => {
            if (result.code === ExportResultCode.FAILED && isNotFoundError(result.error)) {
                this.disabled = true;
            }
            resultCallback(result);
        });
    }

    shutdown(): Promise<void> {
        return this.inner.shutdown();
    }
}

class SilencingLogExporter implements LogRecordExporter {
    private disabled = false;
    private readonly inner: LogRecordExporter;

    constructor(inner: LogRecordExporter) {
        this.inner = inner;
    }

    export(records: ReadableLogRecord[], resultCallback: ExportCallback): void {
        if (this.disabled) {
            resultCallback({ code: ExportResultCode.SUCCESS });
            return;
        }
        this.inner.export(records, (result) => {
            if (result.code === ExportResultCode.FAILED && isNotFoundError(result.error)) {
                this.disabled = true;
            }
            resultCallback(result);
        });
    }

    shutdown(): Promise<void> {
        return this.inner.shutdown();
    }

    forceFlush(): Promise<void> {
        return this.inner.forceFlush();
    }
}

function errorParts(error: unknown): { name: string; message: string; stack?: string } {
    if (error instanceof Error) {
        return { message: error.message, name: error.name || 'Error', stack: error.stack };
    }
    return { message: String(error), name: 'UnknownError' };
}

interface ErrorSpan {
    kind: string;
    message: string;
    name: string;
    safeBody: string;
    stack?: string;
}

function recordErrorSpan(span: ErrorSpan): void {
    const tracer = trace.getTracer(SERVICE_NAME);
    const errorSpan = tracer.startSpan('browser.error');
    errorSpan.setAttribute('error.kind', span.kind);
    errorSpan.setAttribute('error.type', redactText(span.name));
    errorSpan.recordException({
        message: redactText(span.message),
        name: span.name,
        stack: span.stack ? redactText(span.stack) : undefined,
    });
    errorSpan.setStatus({ code: SpanStatusCode.ERROR, message: span.safeBody });
    errorSpan.end();
}

function emitErrorLog(kind: string, name: string, safeBody: string): void {
    appLogger?.emit({
        attributes: sanitizeAttributes({ 'error.kind': kind, 'error.type': name }),
        body: safeBody,
        severityNumber: SeverityNumber.ERROR,
        severityText: 'ERROR',
    });
}

/** Report an uncaught error both as a span exception event and a log record. */
function reportError(kind: string, error: unknown): void {
    const { name, message, stack } = errorParts(error);
    const safeBody = redactText(`${name}: ${message}`);
    // Telemetry must never break the app: a failure is logged, not thrown.
    try {
        recordErrorSpan({ kind, message, name, safeBody, stack });
    } catch (telemetryError) {
        console.error('telemetry: could not record the error span', telemetryError);
    }
    try {
        emitErrorLog(kind, name, safeBody);
    } catch (telemetryError) {
        console.error('telemetry: could not emit the error log', telemetryError);
    }
}

function listenForErrors(): void {
    useEventListener(window, 'error', (event) => {
        reportError('uncaught-error', event.error ?? event.message);
    });
    useEventListener(window, 'unhandledrejection', (event) => {
        reportError('unhandled-rejection', event.reason);
    });
}

function severityForLevel(level: TelemetryLevel): {
    severityNumber: SeverityNumber;
    severityText: string;
} {
    switch (level) {
        case 'debug': {
            return { severityNumber: SeverityNumber.DEBUG, severityText: 'DEBUG' };
        }
        case 'warn': {
            return { severityNumber: SeverityNumber.WARN, severityText: 'WARN' };
        }
        case 'error': {
            return { severityNumber: SeverityNumber.ERROR, severityText: 'ERROR' };
        }
        default: {
            return { severityNumber: SeverityNumber.INFO, severityText: 'INFO' };
        }
    }
}

/** Writes one event log through the OTLP log pipeline (the gate lives in ./gate.ts). */
function emitLog(event: string, attributes: Record<string, unknown>, level: TelemetryLevel): void {
    if (!appLogger) {
        return;
    }
    const { severityNumber, severityText } = severityForLevel(level);
    appLogger.emit({
        attributes: { 'event.name': event, ...sanitizeAttributes(attributes) },
        body: redactText(event),
        severityNumber,
        severityText,
    });
}

type TelemetryResource = ReturnType<typeof resourceFromAttributes>;

function startTracing(resource: TelemetryResource): void {
    const traceExporter = new SilencingSpanExporter(
        new OTLPTraceExporter({ url: `${location.origin}${TRACES_PATH}` }),
    );
    const tracerProvider = new WebTracerProvider({
        resource,
        spanProcessors: [new BatchSpanProcessor(traceExporter)],
    });
    tracerProvider.register({ contextManager: new ZoneContextManager() });
}

function startLogging(resource: TelemetryResource): void {
    const logExporter = new SilencingLogExporter(
        new OTLPLogExporter({ url: `${location.origin}${LOGS_PATH}` }),
    );
    const loggerProvider = new LoggerProvider({
        processors: [new BatchLogRecordProcessor({ exporter: logExporter })],
        resource,
    });
    logs.setGlobalLoggerProvider(loggerProvider);
    appLogger = loggerProvider.getLogger(SERVICE_NAME);
    setTelemetryEmitter(emitLog);
}

function requestUrl(request: unknown): string | undefined {
    if (typeof request === 'string') {
        return request;
    }
    return request instanceof Request ? request.url : undefined;
}

function installInstrumentations(): void {
    // The browser-instrumentation classes share one base class that starts patching on
    // enable(), so they are enabled directly instead of through registerInstrumentations.
    new DocumentLoadInstrumentation().enable();
    new FetchInstrumentation({
        // Redact query strings; request/response bodies are never read.
        applyCustomAttributesOnSpan: (span, request) => {
            const rawUrl = requestUrl(request);
            if (typeof rawUrl === 'string') {
                span.setAttribute('http.url', stripQuery(rawUrl));
            }
        },
        // Never trace the telemetry proxy itself (feedback loop).
        ignoreUrls: [OTLP_PROXY_PATTERN],
        // Propagate W3C traceparent to same-origin backend API calls only.
        propagateTraceHeaderCorsUrls: [API_PATH_PATTERN],
    }).enable();
    listenForErrors();
}

export function initBrowserTelemetry(): void {
    if (started || typeof window === 'undefined' || !isTelemetryEnabled()) {
        return;
    }
    started = true;
    try {
        const resource = resourceFromAttributes({ 'service.name': SERVICE_NAME });
        startTracing(resource);
        startLogging(resource);
        installInstrumentations();
    } catch (error) {
        // Telemetry must never break the app: a failure is logged, not thrown.
        console.error('telemetry: browser telemetry did not start', error);
    }
}

// The telemetry switch and the event emitter callers use. Small and eager on
// purpose: the OpenTelemetry SDK itself lives in ./browser.ts and is loaded
// only when telemetry is enabled (see main.ts), so call sites here never pull
// the SDK into the first-load bundle.

/** Enabled in production builds, or in any build when VITE_TELEMETRY=1. */
export function isTelemetryEnabled(): boolean {
    return import.meta.env.PROD || import.meta.env.VITE_TELEMETRY === '1';
}

export type TelemetryLevel = 'debug' | 'info' | 'warn' | 'error';

/** Debug event logs ship only when VITE_TELEMETRY_LEVEL=debug; default is info. */
function isDebugTelemetry(): boolean {
    return import.meta.env.VITE_TELEMETRY_LEVEL === 'debug';
}

type TelemetryEmitter = (
    event: string,
    attributes: Record<string, unknown>,
    level: TelemetryLevel,
) => void;

let emitter: TelemetryEmitter | null = null;

/** Registered once by ./browser.ts when the SDK starts. */
export function setTelemetryEmitter(next: TelemetryEmitter): void {
    emitter = next;
}

/**
 * Emit an event log through the Sentry log pipeline. Every attribute and the
 * body go through the redaction helpers (in ./browser.ts); the event name is a
 * static kebab-case constant from the caller. Debug events are dropped unless
 * VITE_TELEMETRY_LEVEL=debug. Never throws; a no-op until the SDK has started, so
 * call sites need no guards.
 */
export function emitTelemetryEvent(
    event: string,
    attributes: Record<string, unknown>,
    level: TelemetryLevel = 'info',
): void {
    if (emitter === null) {
        return;
    }
    if (level === 'debug' && !isDebugTelemetry()) {
        return;
    }
    try {
        emitter(event, attributes, level);
    } catch {
        // Telemetry must never break the app.
    }
}

type TelemetrySpanRecorder = (
    name: string,
    attributes: Record<string, string | number | boolean>,
    failed: boolean,
) => string | undefined;

let spanRecorder: TelemetrySpanRecorder | null = null;

/** Registered once by ./browser.ts when the SDK starts. */
export function setTelemetrySpanRecorder(next: TelemetrySpanRecorder): void {
    spanRecorder = next;
}

/**
 * Record one short span (its own trace when no span is active) and return the
 * trace id, or `undefined` when telemetry has not started. Attributes go
 * through the redaction helpers in ./browser.ts. Never throws.
 */
export function recordTelemetrySpan(
    name: string,
    attributes: Record<string, string | number | boolean>,
    failed: boolean,
): string | undefined {
    if (spanRecorder === null) {
        return undefined;
    }
    try {
        return spanRecorder(name, attributes, failed);
    } catch {
        // Telemetry must never break the app.
        return undefined;
    }
}

// The telemetry switch and the event emitter callers use. Small and eager on
// purpose: the OpenTelemetry SDK itself lives in ./browser.ts and is loaded
// only when telemetry is enabled (see main.ts), so call sites here never pull
// the SDK into the first-load bundle.

/** Enabled in production builds, or in any build when VITE_OTEL=1. */
export function isTelemetryEnabled(): boolean {
    return import.meta.env.PROD || import.meta.env.VITE_OTEL === '1';
}

export type TelemetryLevel = 'debug' | 'info' | 'warn' | 'error';

/** Debug event logs ship only when VITE_OTEL_LEVEL=debug; default is info. */
export function isDebugTelemetry(): boolean {
    return import.meta.env.VITE_OTEL_LEVEL === 'debug';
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
 * Emit an event log through the OTLP log pipeline. Every attribute and the
 * body go through the redaction helpers (in ./browser.ts); the event name is a
 * static kebab-case constant from the caller. Debug events are dropped unless
 * VITE_OTEL_LEVEL=debug. Never throws; a no-op until the SDK has started, so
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

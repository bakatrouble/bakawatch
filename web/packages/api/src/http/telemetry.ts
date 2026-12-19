// GET /api/telemetry: where the browser reports to Sentry. Telemetry is off
// (null) when the server has no browser DSN or the request fails; the page
// works the same either way.

import type { BrowserTelemetryConfig } from '@bakawatch/shared/telemetry/browser.ts';

import { telemetry as telemetrySdk } from '../generated';

export async function fetchTelemetryConfig(): Promise<BrowserTelemetryConfig | null> {
    try {
        const result = await telemetrySdk();
        const body = result.data;
        if (
            result.error !== undefined ||
            body === undefined ||
            body.dsn === null ||
            body.tunnel === null
        ) {
            return null;
        }
        return {
            dsn: body.dsn,
            tunnel: body.tunnel,
            environment: body.environment,
            release: body.release,
            replaysOnErrorSampleRate: body.replaysOnErrorSampleRate,
            replaysSessionSampleRate: body.replaysSessionSampleRate,
            tracesSampleRate: body.tracesSampleRate,
        };
    } catch {
        return null;
    }
}

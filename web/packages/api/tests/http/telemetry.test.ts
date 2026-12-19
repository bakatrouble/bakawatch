import { describe, expect, it, vi } from 'vitest';

import { fetchTelemetryConfig } from '../../src/http/telemetry';

const { telemetryMock } = vi.hoisted(() => ({ telemetryMock: vi.fn() }));

vi.mock('../../src/generated', () => ({ telemetry: telemetryMock }));

describe('fetchTelemetryConfig', () => {
    it('returns the browser project when the server names one', async () => {
        telemetryMock.mockResolvedValueOnce({
            data: {
                dsn: 'https://k@sentry.example/2',
                tunnel: '/api/otlp/v1/traces',
                environment: 'staging',
                release: 'abc123',
                replaysOnErrorSampleRate: 1,
                replaysSessionSampleRate: 0.1,
                tracesSampleRate: 0.5,
            },
            error: undefined,
        });
        await expect(fetchTelemetryConfig()).resolves.toEqual({
            dsn: 'https://k@sentry.example/2',
            tunnel: '/api/otlp/v1/traces',
            environment: 'staging',
            release: 'abc123',
            replaysOnErrorSampleRate: 1,
            replaysSessionSampleRate: 0.1,
            tracesSampleRate: 0.5,
        });
    });

    it('is off when the server has no browser DSN', async () => {
        telemetryMock.mockResolvedValueOnce({
            data: {
                dsn: null,
                tunnel: null,
                environment: 'production',
                release: null,
                replaysOnErrorSampleRate: 1,
                replaysSessionSampleRate: 0.1,
                tracesSampleRate: 1,
            },
            error: undefined,
        });
        await expect(fetchTelemetryConfig()).resolves.toBeNull();
    });

    it('is off when the request fails', async () => {
        telemetryMock.mockResolvedValueOnce({ data: undefined, error: { status: 500 } });
        await expect(fetchTelemetryConfig()).resolves.toBeNull();
        telemetryMock.mockRejectedValueOnce(new Error('offline'));
        await expect(fetchTelemetryConfig()).resolves.toBeNull();
    });
});

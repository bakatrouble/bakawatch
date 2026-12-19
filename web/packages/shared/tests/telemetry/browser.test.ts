import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { App } from 'vue';

const sentry = vi.hoisted(() => ({
    browserTracingIntegration: vi.fn((options: unknown) => ({ options })),
    init: vi.fn(),
    replayIntegration: vi.fn((options: unknown) => ({ replay: options })),
    logger: { debug: vi.fn(), error: vi.fn(), info: vi.fn(), warn: vi.fn() },
    startSpan: vi.fn(
        (
            _options: unknown,
            callback: (span: {
                setStatus: (status: unknown) => void;
                spanContext: () => { traceId: string };
            }) => string,
        ) => callback({ setStatus: sentry.setStatus, spanContext: () => ({ traceId: 'trace-1' }) }),
    ),
    setStatus: vi.fn(),
    withStaticSpan: vi.fn((callback: unknown) => callback),
}));

vi.mock('@sentry/vue', () => sentry);

const config = {
    dsn: 'https://k@sentry.example/2',
    tunnel: '/api/otlp/v1/traces',
    environment: 'staging',
    release: 'abc123',
    replaysOnErrorSampleRate: 1,
    replaysSessionSampleRate: 0.1,
    tracesSampleRate: 0.25,
};
const app = {} as App;
const router = { beforeEach: vi.fn(), onError: vi.fn() };

type InitOptions = {
    beforeSend: (event: Record<string, unknown>) => Record<string, unknown>;
    beforeSendLog: (log: Record<string, unknown>) => Record<string, unknown>;
    beforeSendSpan: (span: Record<string, unknown>) => Record<string, unknown>;
    [key: string]: unknown;
};

async function start() {
    vi.resetModules();
    const { initBrowserTelemetry } = await import('../../src/telemetry/browser');
    initBrowserTelemetry(app, router, config);
    return sentry.init.mock.calls[0]?.[0] as InitOptions;
}

beforeEach(() => {
    vi.stubGlobal('window', {});
    for (const fn of [
        sentry.init,
        sentry.startSpan,
        sentry.setStatus,
        sentry.logger.debug,
        sentry.logger.error,
        sentry.logger.info,
        sentry.logger.warn,
    ]) {
        fn.mockClear();
    }
});

describe('initBrowserTelemetry', () => {
    it('starts the client with the server-named project and keeps request data off', async () => {
        const options = await start();
        expect(options).toMatchObject({
            app,
            dataCollection: { cookies: false, httpHeaders: false, urlQueryParams: false },
            dsn: config.dsn,
            environment: 'staging',
            release: 'abc123',
            replaysOnErrorSampleRate: 1,
            replaysSessionSampleRate: 0.1,
            traceLifecycle: 'static',
            tunnel: '/api/otlp/v1/traces',
            tracesSampleRate: 0.25,
        });
    });

    it('records replays with text and media unmasked', async () => {
        await start();
        expect(sentry.replayIntegration).toHaveBeenCalledWith({
            blockAllMedia: false,
            maskAllText: false,
        });
    });

    it('starts once', async () => {
        vi.resetModules();
        const { initBrowserTelemetry } = await import('../../src/telemetry/browser');
        initBrowserTelemetry(app, router, config);
        initBrowserTelemetry(app, router, config);
        expect(sentry.init).toHaveBeenCalledTimes(1);
    });

    it('redacts logs, errors and spans before they leave', async () => {
        const options = await start();
        const log = options.beforeSendLog({
            attributes: { password: 'hunter2', room: 'tidy-otter' },
            message: 'loaded https://x.example/a?token=abc',
        });
        expect(log).toMatchObject({
            attributes: { password: '[REDACTED]', room: 'tidy-otter' },
            message: 'loaded https://x.example/a',
        });
        const event = options.beforeSend({
            exception: { values: [{ value: 'failed https://x.example/b?sig=1' }] },
            request: { url: 'https://x.example/c?token=abc' },
        });
        expect(event).toMatchObject({
            exception: { values: [{ value: 'failed https://x.example/b' }] },
            request: { url: 'https://x.example/c' },
        });
        const span = options.beforeSendSpan({
            data: { 'http.url': 'https://x.example/d?sig=1' },
            description: 'GET https://x.example/d?sig=1',
        });
        expect(span).toMatchObject({
            data: { 'http.url': 'https://x.example/d' },
            description: 'GET https://x.example/d',
        });
    });

    it('sends events as logs and short spans as their own traces once started', async () => {
        vi.resetModules();
        const gate = await import('../../src/telemetry/gate');
        expect(gate.recordTelemetrySpan('player.media-error', {}, true)).toBeUndefined();
        const { initBrowserTelemetry } = await import('../../src/telemetry/browser');
        initBrowserTelemetry(app, router, config);
        gate.emitTelemetryEvent(
            'route.navigation',
            { token: 'x', 'room.id': 'tidy-otter' },
            'warn',
        );
        expect(sentry.logger.warn).toHaveBeenCalledWith('route.navigation', {
            'event.name': 'route.navigation',
            'room.id': 'tidy-otter',
            token: '[REDACTED]',
        });
        expect(gate.recordTelemetrySpan('player.media-error', { code: 4 }, true)).toBe('trace-1');
        expect(sentry.setStatus).toHaveBeenCalledWith({ code: 2, message: 'player.media-error' });
    });
});

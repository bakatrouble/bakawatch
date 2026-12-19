import { expect, test } from '@playwright/test';

import { createRandomRoom } from './support/helpers';

const TUNNEL = '**/api/otlp/v1/traces';

test('the browser reports to the Sentry project the server names', async ({ page }) => {
    await page.route('**/api/telemetry', (route) =>
        route.fulfill({
            json: {
                dsn: 'http://publickey@sentry.invalid/2',
                tunnel: '/api/otlp/v1/traces',
                environment: 'e2e',
                release: null,
                replaysOnErrorSampleRate: 1,
                replaysSessionSampleRate: 1,
                tracesSampleRate: 1,
            },
        }),
    );
    const itemTypes = new Set<string>();
    await page.route(TUNNEL, async (route) => {
        const request = route.request();
        if (request.method() === 'POST') {
            const body = request.postDataBuffer()?.toString('latin1') ?? '';
            for (const match of body.matchAll(/"type":"(?<type>[a-z_]+)"/g)) {
                itemTypes.add(match.groups?.type ?? '');
            }
        }
        await route.fulfill({
            body: '{}',
            headers: {
                'access-control-allow-headers': '*',
                'access-control-allow-origin': '*',
                'content-type': 'application/json',
            },
            status: 200,
        });
    });

    await createRandomRoom(page);
    // The envelopes go to the same-origin tunnel. A page load is a transaction, the SDK's log buffer flushes as logs, and
    // a session replay starts with its first segment.
    await expect
        .poll(() => [...itemTypes].toSorted(), { timeout: 30_000 })
        .toEqual(expect.arrayContaining(['log', 'replay_event', 'transaction']));
});

test('the browser starts nothing when the server names no browser project', async ({ page }) => {
    let sent = 0;
    await page.route(TUNNEL, (route) => {
        sent += 1;
        return route.abort();
    });
    const answer = await page.request.get('/api/telemetry');
    expect(await answer.json()).toMatchObject({ dsn: null });
    await createRandomRoom(page);
    expect(sent).toBe(0);
});

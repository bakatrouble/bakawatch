// Room errors are toasts, each room:error shows once, and a dropped socket is
// reopened by the client, which rejoins the room.
import { expect, test, type WebSocketRoute } from '@playwright/test';
import { TIMEOUTS } from './support/config';
import { createRandomRoom, expectViewerCount } from './support/helpers';

test('a room:error is exactly one toast and no inline copy', async ({ page }) => {
    const sockets: WebSocketRoute[] = [];
    await page.routeWebSocket(/\/api\/ws/, (ws) => {
        ws.connectToServer();
        sockets.push(ws);
    });
    await createRandomRoom(page);
    await expectViewerCount(page, 1);
    await expect.poll(() => sockets.length, { timeout: TIMEOUTS.ui }).toBeGreaterThan(0);

    await sockets[0]?.send(
        JSON.stringify({
            type: 'room:error',
            payload: { code: 'rate_limited', retryAfterMs: 1500 },
        }),
    );
    // oxlint-disable-next-line e2e/no-content-assertions -- server-defined rate-limit message
    const toast = page.getByText('Too many actions; slow down a moment. Try again in 2s.', {
        exact: true,
    });
    await expect(toast).toBeVisible({ timeout: TIMEOUTS.ui });
    // One copy only: the old inline line would double this count.
    await expect(toast).toHaveCount(1);
});

test('a dropped socket is reopened and the viewer rejoins the room', async ({ page }) => {
    const sockets: WebSocketRoute[] = [];
    await page.routeWebSocket(/\/api\/ws/, (ws) => {
        ws.connectToServer();
        sockets.push(ws);
    });
    await createRandomRoom(page);
    await expectViewerCount(page, 1);
    await expect.poll(() => sockets.length, { timeout: TIMEOUTS.ui }).toBeGreaterThan(0);

    // Drop the open socket: the client's own reconnect loop takes over.
    await sockets[0]?.close();

    await expect.poll(() => sockets.length, { timeout: TIMEOUTS.ui }).toBeGreaterThan(1);
    await expectViewerCount(page, 1);
});

test('a room toast shows while an element is fullscreen', async ({ page }) => {
    const sockets: WebSocketRoute[] = [];
    await page.routeWebSocket(/\/api\/ws/, (ws) => {
        ws.connectToServer();
        sockets.push(ws);
    });
    await createRandomRoom(page);
    await expectViewerCount(page, 1);
    await expect.poll(() => sockets.length, { timeout: TIMEOUTS.ui }).toBeGreaterThan(0);

    // Fullscreen needs a user gesture; a click provides it.
    await page.locator('.room-layout').click({ position: { x: 1, y: 1 } });
    // The toaster moves into the fullscreen element on the `fullscreenchange` event,
    // which comes after `fullscreenElement` is already set. Wait for that event, so a
    // toast sent next is mounted in the fullscreen element.
    const fullscreenChanged = page.evaluate(
        () =>
            new Promise<void>((resolve) =>
                document.addEventListener('fullscreenchange', () => resolve(), { once: true }),
            ),
    );
    // A room element, not the document: the browser shows only the fullscreen element.
    await page.evaluate(() =>
        document.querySelector<HTMLElement>('.room-layout')?.requestFullscreen(),
    );
    await fullscreenChanged;
    await expect
        .poll(() => page.evaluate(() => document.fullscreenElement !== null), {
            timeout: TIMEOUTS.ui,
        })
        .toBe(true);

    await sockets[0]?.send(
        JSON.stringify({
            type: 'room:error',
            payload: { code: 'rate_limited', retryAfterMs: 1500 },
        }),
    );
    // oxlint-disable-next-line e2e/no-content-assertions -- server-defined rate-limit message
    const toast = page.getByText('Too many actions; slow down a moment. Try again in 2s.', {
        exact: true,
    });
    await expect(toast).toBeVisible({ timeout: TIMEOUTS.ui });
    // The toast is inside the fullscreen element, the only thing the browser shows.
    const inside = await toast.evaluate(
        (node) => document.fullscreenElement?.contains(node) ?? false,
    );
    expect(inside).toBe(true);
});

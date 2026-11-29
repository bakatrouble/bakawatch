// Room messages are toasts: nothing sits above the player, each room:error is
// one toast (never an inline copy as well), and a dropped socket shows one
// in-progress "Reconnecting…" toast that clears when the socket comes back.
import { expect, type Page, test, type WebSocketRoute } from '@playwright/test';
import { TIMEOUTS } from './support/config';
import { createRandomRoom, expectViewerCount } from './support/helpers';

/** Record every toast text the page renders, including ones that only flash. */
async function recordToasts(page: Page): Promise<void> {
    await page.addInitScript(() => {
        const seen: string[] = [];
        (window as unknown as { __roomToastLog: string[] }).__roomToastLog = seen;
        new MutationObserver(() => {
            // Toast text lives in the sonner list item (the aria-hidden live region
            // is only filled after two frames, too late for a short reconnect).
            for (const element of document.querySelectorAll(
                '[data-sonner-toast], [role="alert"]',
            )) {
                const text = (element.textContent ?? '').trim();
                if (text !== '' && !seen.includes(text)) {
                    seen.push(text);
                }
            }
        }).observe(document, { childList: true, subtree: true });
    });
}

function toastRecord(page: Page): Promise<string[]> {
    return page.evaluate(
        () => (window as unknown as { __roomToastLog?: string[] }).__roomToastLog ?? [],
    );
}

test('the room page keeps no message line above the player', async ({ page }) => {
    await createRandomRoom(page);
    await expect(page.locator('.room-layout')).toBeVisible({ timeout: TIMEOUTS.ui });
    // The old strip of message lines between the header and the layout is
    // gone, and nothing renders the connecting line in its place.
    await expect(page.locator('.room-page > p')).toHaveCount(0);
    await expect(page.getByText('Connecting to room…')).toHaveCount(0);
});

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
    const toast = page.getByText('Too many actions; slow down a moment. Try again in 2s.', {
        exact: true,
    });
    await expect(toast).toBeVisible({ timeout: TIMEOUTS.ui });
    // One copy only: the old inline line would double this count.
    await expect(toast).toHaveCount(1);
});

test('a dropped socket shows Reconnecting… and then Reconnected', async ({ page }) => {
    await recordToasts(page);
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

    await expect(page.getByText('Reconnected', { exact: true })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    // The in-progress toast was on screen while the socket was down (it may
    // already be gone by now) and cleared when the socket came back.
    const seen = await toastRecord(page);
    expect(seen.some((text) => text.includes('Reconnecting…'))).toBe(true);
    await expect(page.getByText('Reconnecting…', { exact: true })).toHaveCount(0);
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
    // A room element, not the document: the browser shows only the fullscreen element.
    await page.evaluate(() =>
        document.querySelector<HTMLElement>('.room-layout')?.requestFullscreen(),
    );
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

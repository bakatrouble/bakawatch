// Loading states: skeletons hold the place of the content while the room, the
// session and the owned-rooms list load, and no bare "Loading..." text is drawn.
// Responses are held with Playwright routes and released by the test.
import { type Page, expect, test } from '@playwright/test';

import { TIMEOUTS } from './support/config';
import { createRandomRoom, registerViaApi } from './support/helpers';

/** A gate the test opens to let held responses through. */
function holdGate(): { gate: Promise<void>; release: () => void } {
    let release: () => void = noop;
    const gate = new Promise<void>((resolve) => {
        release = resolve;
    });
    return { gate, release };
}

function noop(): undefined {
    return undefined;
}

/** Holds the session fetch until the returned release function is called. */
async function holdSessionResponse(page: Page): Promise<() => void> {
    const { gate, release } = holdGate();
    await page.route('**/api/me', async (route) => {
        await gate;
        await route.continue();
    });
    return release;
}

test('the header shows a skeleton, not the logged-out controls, until the session loads', async ({
    page,
}) => {
    await registerViaApi(page.context());
    const release = await holdSessionResponse(page);

    await page.goto('/');
    await expect(page.locator('[data-slot="skeleton"]').first()).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await expect(page.getByTestId('header-login-button')).toHaveCount(0);
    await expect(page.getByTestId('header-register-button')).toHaveCount(0);

    release();
    await expect(page.getByTestId('account-menu-trigger')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await expect(page.getByTestId('header-login-button')).toHaveCount(0);
    await expect(page.locator('[data-slot="skeleton"]')).toHaveCount(0);
});

test('the room page shows a loading state until the first snapshot', async ({ page }) => {
    const roomId = await createRandomRoom(page);
    const { gate, release } = holdGate();
    // The session fetch holds the skeleton open: the room sets its id when the
    // session lands, so without this gate the skeleton is only on screen for a
    // few frames and the check races the fetch.
    await page.route('**/api/me', async (route) => {
        await gate;
        await route.continue();
    });
    // Every server frame waits for the gate, so the snapshot cannot land yet.
    await page.routeWebSocket(/\/api\/ws/, (ws) => {
        const server = ws.connectToServer();
        ws.onMessage((message) => server.send(message));
        server.onMessage(async (message) => {
            await gate;
            ws.send(message);
        });
    });

    await page.reload();
    await expect(page).toHaveURL(new RegExp(`/room/${roomId}$`));
    const skeleton = page.getByTestId('room-loading-skeleton');
    await expect(skeleton).toBeVisible({ timeout: TIMEOUTS.ui });

    release();
    await expect(skeleton).toHaveCount(0, { timeout: TIMEOUTS.ui });
});

test('My rooms shows skeleton rows while the owned rooms load', async ({ page }) => {
    await registerViaApi(page.context());
    const { gate, release } = holdGate();
    await page.route('**/api/me/rooms', async (route) => {
        await gate;
        await route.continue();
    });

    await page.goto('/');
    await page.getByTestId('account-menu-trigger').click();
    await page.getByTestId('account-menu-my-rooms').click();
    const loading = page.getByTestId('my-rooms-loading');
    await expect(loading).toBeVisible({
        timeout: TIMEOUTS.ui,
    });

    release();
    await expect(loading).toHaveCount(0, {
        timeout: TIMEOUTS.ui,
    });
});

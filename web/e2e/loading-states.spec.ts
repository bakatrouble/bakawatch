// Loading states: skeletons hold the place of the content while the room, the
// session and the owned-rooms list load, and no bare "Loading…" text is drawn.
// Responses are held with Playwright routes and released by the test.
import { expect, test } from '@playwright/test';
import { TIMEOUTS } from './support/config';
import { createRandomRoom, registerViaApi } from './support/helpers';

/** A gate the test opens to let held responses through. */
function holdGate(): { gate: Promise<void>; release: () => void } {
    let release: () => void = () => undefined;
    const gate = new Promise<void>((resolve) => {
        release = resolve;
    });
    return { gate, release };
}

test('the header shows a skeleton, not the logged-out controls, until the session loads', async ({
    page,
}) => {
    const account = await registerViaApi(page.context());
    const { gate, release } = holdGate();
    await page.route('**/api/me', async (route) => {
        await gate;
        await route.continue();
    });

    await page.goto('/');
    await expect(page.locator('[data-slot="skeleton"]').first()).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await expect(page.getByRole('button', { name: 'Log in', exact: true })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Register', exact: true })).toHaveCount(0);

    release();
    await expect(page.getByRole('button', { name: account.username })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await expect(page.getByRole('button', { name: 'Log in', exact: true })).toHaveCount(0);
    await expect(page.locator('[data-slot="skeleton"]')).toHaveCount(0);
});

test('the room page holds its layout with skeletons until the first snapshot', async ({ page }) => {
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
    const skeleton = page.getByRole('status', { name: 'Loading room' });
    await expect(skeleton).toBeVisible({ timeout: TIMEOUTS.ui });
    await expect(skeleton.locator('.room-stage')).toBeVisible();
    await expect(page.getByText('Loading room…')).toHaveCount(0);

    release();
    await expect(skeleton).toHaveCount(0, { timeout: TIMEOUTS.ui });
    await expect(page.locator('h1.room-header-title')).toHaveText(`Room ${roomId}`);
});

test('My rooms shows skeleton rows while the owned rooms load', async ({ page }) => {
    const account = await registerViaApi(page.context());
    const { gate, release } = holdGate();
    await page.route('**/api/me/rooms', async (route) => {
        await gate;
        await route.continue();
    });

    await page.goto('/');
    await page.getByRole('button', { name: account.username }).click();
    await page.getByRole('menuitem', { name: 'My rooms', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'My rooms' });
    await expect(dialog.getByRole('status', { name: 'Loading rooms' })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await expect(dialog.getByText('Loading rooms…')).toHaveCount(0);

    release();
    await expect(dialog.getByRole('status', { name: 'Loading rooms' })).toHaveCount(0, {
        timeout: TIMEOUTS.ui,
    });
});

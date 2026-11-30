// A failed GET /api/me must not leave a page blank or on its loading text:
// room, player, embed and control show a retry state, and a login-only route
// opens the login modal over home instead of rejecting the navigation.
import { type Page, expect, test } from '@playwright/test';

import { TIMEOUTS } from './support/config';
import { createRandomRoom } from './support/helpers';

/** Fail GET /api/me with a 500 while `failing()` is true. */
async function failSessionWhile(page: Page, failing: () => boolean): Promise<void> {
    await page.route('**/api/me', (route) =>
        failing()
            ? route.fulfill({
                  body: JSON.stringify({ status: 500, title: 'Server error', type: 'about:blank' }),
                  contentType: 'application/json',
                  status: 500,
              })
            : route.continue(),
    );
}

// Each room surface must show its retry state, never the loading copy.
async function expectRetryOnSurfaces(page: Page, roomId: string): Promise<void> {
    const surfaces = ['', '/player', '/embed', '/control'];
    for (const surface of surfaces) {
        await page.goto(`/room/${roomId}${surface}`);
        await expect(
            page.getByRole('alert'),
            `${surface || 'room'} page shows the failure`,
        ).toBeVisible({ timeout: TIMEOUTS.ui });
        // oxlint-disable-next-line e2e/no-content-assertions -- the loading copy is the only stuck-loading signal
        await expect(page.getByText('Connecting to room...')).toHaveCount(0);
    }
}

test('a failed session load shows a retry on the room, player, embed and control pages', async ({
    page,
}) => {
    const roomId = await createRandomRoom(page);
    let failing = true;
    await failSessionWhile(page, () => failing);

    await expectRetryOnSurfaces(page, roomId);

    failing = false;
    await page.getByTestId('session-load-retry').click();
    await expect(page.getByRole('alert')).toHaveCount(0, { timeout: TIMEOUTS.ui });
});

test('a failed session load on a login-only route opens the login modal over home', async ({
    page,
}) => {
    await failSessionWhile(page, () => true);

    await page.goto('/admin');
    await expect(page).toHaveURL(/\/$/, { timeout: TIMEOUTS.ui });
    await expect(page.getByRole('dialog')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
});

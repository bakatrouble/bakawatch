// Room header: the Copy room link button copies the room URL, and the media's
// author from the page appears in the header once media is added.
import { expect, test } from '@playwright/test';

import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectReady,
    roomIdFromUrl,
    routeAuthor,
} from './support/helpers';

test('the copy room link button copies the room URL', async ({ page, context }) => {
    await createRandomRoom(page);
    await context.grantPermissions(['clipboard-read', 'clipboard-write'], {
        origin: new URL(page.url()).origin,
    });

    await page.getByTestId('room-copy-link').click();
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    expect(copied).toBe(`${new URL(page.url()).origin}/room/${roomIdFromUrl(page)}`);
});

test('the media author appears in the header once media is added', async ({ page }) => {
    await routeAuthor(page);
    await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);

    // oxlint-disable-next-line e2e/no-content-assertions -- the author is the routed data
    await expect(page.getByTestId('room-header-author')).toHaveText('Test Channel', {
        timeout: TIMEOUTS.ui,
    });
});

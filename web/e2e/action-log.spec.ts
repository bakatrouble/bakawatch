// The sidebar's Logs tab lists the room's actions: an action taken in the room
// appears in the log.
import { expect, test } from '@playwright/test';

import { MEDIA, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, expectReady } from './support/helpers';

test('an action taken in the room appears in the Logs tab', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);

    await page.getByTestId('room-sidebar-tab-logs').click();
    const log = page.getByTestId('action-log');
    await expect
        .poll(() => log.locator('.log-list-item').count(), { timeout: TIMEOUTS.ui })
        .toBeGreaterThan(0);
});

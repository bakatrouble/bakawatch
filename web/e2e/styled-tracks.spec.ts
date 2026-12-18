import { type Page, expect, test } from '@playwright/test';

import { JELLYFIN, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, expectReady, togglePlayback } from './support/helpers';
import { startAndPause } from './support/subtitle-helpers';

// The styled show (fixture item 1008) carries the same track list as a real multi-language
// ASS release. Choosing the Russian track must draw the Russian track, not the default English one.
const STYLED_ITEM = `${JELLYFIN.base}/web/#/details?id=00000000000000000000000000001008`;

// The primary overlay is the first element carrying the attributes.
function primaryOverlay(page: Page) {
    return page.locator('[data-wanted-track]').first();
}

test('the chosen Russian track is the one the overlay draws', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, STYLED_ITEM);
    await expectReady(page, 0);

    // The skin's control bar appears only once playback has started.
    await startAndPause(page);
    await page.getByTestId('skin-settings-trigger').click();
    await page.getByTestId('settings-row-captions').click();
    await page.getByTestId(/^skin-track-option-Полные/).click();
    await togglePlayback(page);

    await expect(primaryOverlay(page)).toHaveAttribute('data-wanted-track', /^ru-/, {
        timeout: TIMEOUTS.playback,
    });
    await expect(primaryOverlay(page)).toHaveAttribute('data-drawn-track', /^ru-/, {
        timeout: TIMEOUTS.playback,
    });
});

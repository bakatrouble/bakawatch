import { type Page, expect, test } from '@playwright/test';

import { JELLYFIN, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, expectReady, togglePlayback } from './support/helpers';

// The fake Jellyfin movie with two audio languages and text + image subtitles.
const MOVIE = '00000000000000000000000000005000';

async function openTrackListView(page: Page, view: 'audio' | 'captions'): Promise<void> {
    const entry = page.getByTestId(`settings-row-${view}`);
    await entry.click();
    await expect(
        page.getByTestId('skin-track-menu').getByRole('menuitemradio').first(),
    ).toBeVisible({ timeout: TIMEOUTS.ui });

    await page.locator('[data-menu-back]').click();
    await expect(entry).toBeVisible({ timeout: TIMEOUTS.ui });
}

test('the settings menu opens the Audio and Captions track lists and goes back', async ({
    page,
}) => {
    await createRandomRoom(page);
    await addMedia(page, `${JELLYFIN.base}/web/#/details?id=${MOVIE}`);
    await expectReady(page, 0);
    await togglePlayback(page);

    await page.getByTestId('skin-settings-trigger').click();
    for (const view of ['audio', 'captions'] as const) {
        await openTrackListView(page, view);
    }
});

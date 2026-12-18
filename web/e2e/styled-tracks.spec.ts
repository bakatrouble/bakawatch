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
    // The file the renderer fetches for the chosen track: it must be the Russian one.
    const subtitleFile = page.waitForResponse((response) =>
        (response.headers()['content-type'] ?? '').includes('ssa'),
    );
    await page.getByTestId(/^skin-track-option-Полные/).click();
    await togglePlayback(page);

    // Track ids are `<language>-<n>`; the server's Russian codes are `ru` or `rus`.
    await expect
        .poll(() => primaryOverlay(page).getAttribute('data-wanted-track'), {
            timeout: TIMEOUTS.playback,
        })
        .toMatch(/^rus?-/);
    const wanted = await primaryOverlay(page).getAttribute('data-wanted-track');
    await expect(primaryOverlay(page)).toHaveAttribute('data-drawn-track', wanted ?? '', {
        timeout: TIMEOUTS.playback,
    });
    // Playwright's body() re-decodes text/* responses without a charset (as Latin-1), so the
    // bytes are read from the page instead, decoded as UTF-8 like the renderer reads them.
    const url = (await subtitleFile).url();
    const body = await page.evaluate(async (src) => {
        const bytes = await (await fetch(src)).arrayBuffer();
        return new TextDecoder('utf-8').decode(bytes);
    }, url);
    expect(body).toContain('Полные line');
});

import { expect, type Locator, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, expectReady } from './support/helpers';

const CENTER = '.skin-center-controls-cluster .skin-play-button';
const BAR = '.skin-play-button:not(.bg-white)';

/** Padding and box of a button, read from computed style and layout. */
async function paddingOf(locator: Locator) {
    return locator.evaluate((el) => {
        const style = getComputedStyle(el);
        const box = el.getBoundingClientRect();
        return {
            padding: style.paddingTop,
            paddingRight: style.paddingRight,
            width: box.width,
            height: box.height,
        };
    });
}

test('the center play button keeps its padding at normal size', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);

    const center = page.locator(CENTER);
    await expect(center).toBeVisible({ timeout: TIMEOUTS.playback });
    const style = await paddingOf(center);
    expect(style.padding).toBe('16px');
    expect(style.paddingRight).toBe('16px');
});

test('the center play button keeps its padding at compact size', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    await page.setViewportSize({ width: 320, height: 640 });

    const center = page.locator(CENTER);
    await expect(center).toBeVisible({ timeout: TIMEOUTS.playback });
    // The skin picks its compact control size from its own ResizeObserver, so
    // the class lands one layout pass after the resize: poll for it.
    await expect
        .poll(async () => (await paddingOf(center)).padding, { timeout: TIMEOUTS.ui })
        .toBe('12px');
    const style = await paddingOf(center);
    expect(style.paddingRight).toBe('12px');
});

test('the bar play button stays unpadded and 36px square', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);

    const bar = page.locator(BAR).first();
    await expect(bar).toBeAttached({ timeout: TIMEOUTS.playback });
    const style = await paddingOf(bar);
    expect(style.padding).toBe('0px');
    expect(style.width).toBe(36);
    expect(style.height).toBe(36);
});

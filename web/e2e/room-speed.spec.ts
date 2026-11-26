// The Speed row. A permitted viewer's pick is sent as playback:rate, so the room
// takes the rate: every viewer's element follows it and sync keeps it. A viewer
// without playback rights does not see the row.
import { expect, type Page, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectPlaying,
    expectReady,
    joinRoom,
    togglePlayback,
} from './support/helpers';

function videoRate(page: Page): Promise<number> {
    return page.evaluate(() => document.querySelector('video')?.playbackRate ?? 1);
}

function openSkinSettings(page: Page) {
    return page.locator('.video-controls').getByRole('button', { name: 'Settings' }).click();
}

test('an owner speed pick reaches the room and holds on every viewer', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    await togglePlayback(page);
    await expectPlaying(page);

    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);
    await expectReady(viewerPage, 0);

    await openSkinSettings(page);
    await page.getByRole('menuitem', { name: /^Speed/ }).click();
    await page.getByRole('menuitemradio', { name: '1.5×', exact: true }).click();

    await expect.poll(() => videoRate(viewerPage), { timeout: TIMEOUTS.playback }).toBe(1.5);
    // Sync reverts a local-only pick within a control tick; the room rate holds.
    await page.waitForTimeout(2_000);
    expect(await videoRate(page)).toBe(1.5);
    expect(await videoRate(viewerPage)).toBe(1.5);

    await viewer.close();
});

test('a viewer without playback rights does not see the Speed row', async ({ page, browser }) => {
    const roomId = await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);

    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);
    await expectReady(viewerPage, 0);

    // The guest's Settings trigger is not visible, so no menu and no Speed row
    // can be reached (the row itself is also gated on playback rights).
    const trigger = viewerPage
        .locator('.video-controls')
        .getByRole('button', { name: 'Settings', includeHidden: true });
    await expect(trigger).toHaveCount(1);
    await expect(trigger).toBeHidden();

    await viewer.close();
});

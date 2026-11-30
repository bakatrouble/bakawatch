// The Speed row. A permitted viewer's pick is sent as playback:rate, so the room
// takes the rate: every viewer's element follows it and sync keeps it. A viewer
// without playback rights does not see the row.
import { type Browser, type Page, expect, test } from '@playwright/test';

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
    return page.getByTestId('skin-settings-trigger').click();
}

async function addViewer(browser: Browser, roomId: string) {
    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);
    await expectReady(viewerPage, 0);
    return { viewer, viewerPage };
}

async function openRoomWithViewer(page: Page, browser: Browser) {
    const roomId = await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    await togglePlayback(page);
    await expectPlaying(page);
    const { viewer, viewerPage } = await addViewer(browser, roomId);
    return { viewer, viewerPage };
}

test('an owner speed pick reaches the room and holds on every viewer', async ({
    page,
    browser,
}) => {
    const { viewer, viewerPage } = await openRoomWithViewer(page, browser);

    await openSkinSettings(page);
    await page.getByTestId('settings-row-speed').click();
    await page.getByTestId('skin-radio-1.5').click();

    await expect.poll(() => videoRate(viewerPage), { timeout: TIMEOUTS.playback }).toBe(1.5);
    // Sync reverts a local-only pick within a control tick; the room rate holds.
    await page.waitForTimeout(2000);
    expect(await videoRate(page)).toBe(1.5);
    expect(await videoRate(viewerPage)).toBe(1.5);

    await viewer.close();
});

test('a viewer without playback rights does not see the Speed row', async ({ page, browser }) => {
    const roomId = await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);

    const { viewer, viewerPage } = await addViewer(browser, roomId);

    // The guest's Settings trigger is not visible, so no menu and no Speed row
    // can be reached (the row itself is also gated on playback rights).
    const trigger = viewerPage.getByTestId('skin-settings-trigger');
    await expect(trigger).toHaveCount(1);
    await expect(trigger).toBeHidden();

    await viewer.close();
});

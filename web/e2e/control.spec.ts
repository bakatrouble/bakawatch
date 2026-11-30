import {
    type Browser,
    type BrowserContext,
    type Locator,
    type Page,
    expect,
    test,
} from '@playwright/test';

import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectMedia,
    expectReady,
    joinRoom,
    mediaState,
} from './support/helpers';

async function expectPaused(page: Page, paused: boolean): Promise<void> {
    await expect
        .poll(async () => (await mediaState(page))?.paused, { timeout: TIMEOUTS.playback })
        .toBe(paused);
}

async function expectCurrentTimeAbove(page: Page, value: number): Promise<void> {
    await expect
        .poll(async () => (await mediaState(page))?.currentTime ?? 0, {
            timeout: TIMEOUTS.playback,
        })
        .toBeGreaterThan(value);
}

async function expectCurrentTimeBelow(page: Page, value: number): Promise<void> {
    await expect
        .poll(async () => (await mediaState(page))?.currentTime ?? 0, {
            timeout: TIMEOUTS.playback,
        })
        .toBeLessThan(value);
}

async function expectPlaybackRate(page: Page, rate: number): Promise<void> {
    await expect
        .poll(
            async () =>
                await page.evaluate(() => document.querySelector('video')?.playbackRate ?? 1),
            { timeout: TIMEOUTS.playback },
        )
        .toBe(rate);
}

async function expectPlayPause(panel: Locator, viewerPage: Page, paused: boolean): Promise<void> {
    await panel.getByTestId('control-play-toggle').click();
    await expectPaused(viewerPage, paused);
}

async function expectSeekForward(panel: Locator, viewerPage: Page, seconds: number): Promise<void> {
    await panel.getByTestId('control-seek-forward').click();
    await expectCurrentTimeAbove(viewerPage, seconds);
}

async function expectSeekBack(panel: Locator, viewerPage: Page, seconds: number): Promise<void> {
    await panel.getByTestId('control-seek-back').click();
    await expectCurrentTimeBelow(viewerPage, seconds);
}

async function expectRate(panel: Locator, viewerPage: Page, rate: number): Promise<void> {
    await panel.getByTestId(`control-rate-${rate}`).click();
    await expectPlaybackRate(viewerPage, rate);
}

async function openRoomAndViewer(
    page: Page,
    browser: Browser,
): Promise<{ roomId: string; viewer: BrowserContext; viewerPage: Page }> {
    const roomId = await createRandomRoom(page);
    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    await expectMedia(viewerPage);
    return { roomId, viewer, viewerPage };
}

async function openControlPanel(
    page: Page,
    roomId: string,
): Promise<{ control: Page; panel: Locator }> {
    const control = await page.context().newPage();
    await control.goto(`/room/${roomId}/control`);
    const panel = control.getByTestId('control-playback-panel');
    await expect(panel).toBeVisible({ timeout: TIMEOUTS.ui });
    return { control, panel };
}

async function openViewOnlyControl(
    page: Page,
    browser: Browser,
): Promise<{ guest: BrowserContext; panel: Locator }> {
    const roomId = await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);

    const guest = await browser.newContext();
    const guestPage = await guest.newPage();
    await guestPage.goto(`/room/${roomId}/control`);

    const panel = guestPage.getByTestId('control-playback-panel');
    await expect(panel).toBeVisible({ timeout: TIMEOUTS.ui });
    return { guest, panel };
}

async function expectControlsDisabled(panel: Locator): Promise<void> {
    await expect(panel.getByTestId('control-play-toggle')).toBeDisabled();
    await expect(panel.getByTestId('control-seek-forward')).toBeDisabled();
    await expect(panel.getByTestId('control-rate-1.5')).toBeDisabled();
}

test('the control page drives play, seek and rate for the room', async ({ page, browser }) => {
    const { roomId, viewer, viewerPage } = await openRoomAndViewer(page, browser);
    const { control, panel } = await openControlPanel(page, roomId);

    await expectPlayPause(panel, viewerPage, false);
    await expectSeekForward(panel, viewerPage, 8);
    await expectSeekBack(panel, viewerPage, 5);
    await expectRate(panel, viewerPage, 1.5);
    await expectPlayPause(panel, viewerPage, true);

    await control.close();
    await viewer.close();
});

test('a view-only joiner sees the control page with disabled buttons', async ({
    page,
    browser,
}) => {
    const { guest, panel } = await openViewOnlyControl(page, browser);
    await expectControlsDisabled(panel);
    await guest.close();
});

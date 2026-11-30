import { expect, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectMedia,
    expectReady,
    joinRoom,
    mediaState,
} from './support/helpers';

test('the control page drives play, seek and rate for the room', async ({ page, browser }) => {
    const roomId = await createRandomRoom(page);
    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    await expectMedia(viewerPage);

    const control = await page.context().newPage();
    await control.goto(`/room/${roomId}/control`);
    const panel = control.getByTestId('control-playback-panel');
    await expect(panel).toBeVisible({ timeout: TIMEOUTS.ui });

    await panel.getByTestId('control-play-toggle').click();
    await expect
        .poll(async () => (await mediaState(viewerPage))?.paused, { timeout: TIMEOUTS.playback })
        .toBe(false);

    await panel.getByTestId('control-seek-forward').click();
    await expect
        .poll(async () => (await mediaState(viewerPage))?.currentTime ?? 0, {
            timeout: TIMEOUTS.playback,
        })
        .toBeGreaterThan(8);

    await panel.getByTestId('control-seek-back').click();
    await expect
        .poll(async () => (await mediaState(viewerPage))?.currentTime ?? 0, {
            timeout: TIMEOUTS.playback,
        })
        .toBeLessThan(5);

    await panel.getByTestId('control-rate-1.5').click();
    await expect
        .poll(
            async () =>
                await viewerPage.evaluate(() => document.querySelector('video')?.playbackRate ?? 1),
            { timeout: TIMEOUTS.playback },
        )
        .toBe(1.5);

    await panel.getByTestId('control-play-toggle').click();
    await expect
        .poll(async () => (await mediaState(viewerPage))?.paused, { timeout: TIMEOUTS.playback })
        .toBe(true);

    await control.close();
    await viewer.close();
});

test('a view-only joiner sees the control page with disabled buttons', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);

    const guest = await browser.newContext();
    const guestPage = await guest.newPage();
    await guestPage.goto(`/room/${roomId}/control`);

    const panel = guestPage.getByTestId('control-playback-panel');
    await expect(panel).toBeVisible({ timeout: TIMEOUTS.ui });
    await expect(panel.getByTestId('control-play-toggle')).toBeDisabled();
    await expect(panel.getByTestId('control-seek-forward')).toBeDisabled();
    await expect(panel.getByTestId('control-rate-1.5')).toBeDisabled();

    await guest.close();
});

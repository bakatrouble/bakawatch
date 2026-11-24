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
    const panel = control.getByLabel('playback controls');
    await expect(panel).toBeVisible({ timeout: TIMEOUTS.ui });

    await panel.getByRole('button', { name: 'Play', exact: true }).click();
    await expect
        .poll(async () => (await mediaState(viewerPage))?.paused, { timeout: TIMEOUTS.playback })
        .toBe(false);
    await expect(panel).toContainText('playing');

    await panel.getByRole('button', { name: 'forward 10 seconds' }).click();
    await expect
        .poll(async () => (await mediaState(viewerPage))?.currentTime ?? 0, {
            timeout: TIMEOUTS.playback,
        })
        .toBeGreaterThan(8);

    await panel.getByRole('button', { name: 'back 10 seconds' }).click();
    await expect
        .poll(async () => (await mediaState(viewerPage))?.currentTime ?? 0, {
            timeout: TIMEOUTS.playback,
        })
        .toBeLessThan(5);

    await panel.getByRole('button', { name: 'rate 1.5' }).click();
    await expect
        .poll(
            async () =>
                await viewerPage.evaluate(() => document.querySelector('video')?.playbackRate ?? 1),
            { timeout: TIMEOUTS.playback },
        )
        .toBe(1.5);

    await panel.getByRole('button', { name: 'Pause', exact: true }).click();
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

    await expect(guestPage.getByText('View-only', { exact: true })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    const panel = guestPage.getByLabel('playback controls');
    await expect(panel.getByRole('button', { name: 'Play', exact: true })).toBeDisabled();
    await expect(panel.getByRole('button', { name: 'forward 10 seconds' })).toBeDisabled();
    await expect(panel.getByRole('button', { name: 'rate 1.5' })).toBeDisabled();

    await guest.close();
});

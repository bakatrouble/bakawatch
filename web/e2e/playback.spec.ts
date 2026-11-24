import { expect, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectMedia,
    expectReady,
    joinRoom,
    mediaState,
    togglePlayback,
} from './support/helpers';

/** Player state of one page, waiting for the media element to exist. */
async function state(page: Parameters<typeof mediaState>[0]) {
    await expect
        .poll(async () => (await mediaState(page)) !== null, { timeout: TIMEOUTS.playback })
        .toBe(true);
    const value = await mediaState(page);
    expect(value).not.toBeNull();
    return value as NonNullable<typeof value>;
}

test('playback syncs between the owner and a viewer, including seek and late join', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);
    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);

    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    await expectMedia(viewerPage);

    // Play: the viewer's element follows without a local gesture.
    await togglePlayback(page);
    await expect
        .poll(async () => (await state(viewerPage)).paused, { timeout: TIMEOUTS.playback })
        .toBe(false);
    const before = (await state(viewerPage)).currentTime;
    await expect
        .poll(async () => (await state(viewerPage)).currentTime, { timeout: TIMEOUTS.playback })
        .toBeGreaterThan(before + 0.3);

    // Pause syncs too.
    await togglePlayback(page);
    await expect
        .poll(async () => (await state(viewerPage)).paused, { timeout: TIMEOUTS.playback })
        .toBe(true);

    // Seek from the phone remote: +10 s moves both players to the same spot.
    const control = await page.context().newPage();
    await control.goto(`/room/${roomId}/control`);
    await control.getByRole('button', { name: 'forward 10 seconds' }).click();
    await expect
        .poll(async () => (await state(viewerPage)).currentTime, { timeout: TIMEOUTS.playback })
        .toBeGreaterThan(8);
    await expect
        .poll(async () => (await state(page)).currentTime, { timeout: TIMEOUTS.playback })
        .toBeGreaterThan(8);
    const ownerTime = (await state(page)).currentTime;
    const viewerTime = (await state(viewerPage)).currentTime;
    expect(Math.abs(ownerTime - viewerTime)).toBeLessThan(1.5);

    // A viewer who arrives later starts near the room's position.
    const late = await browser.newContext();
    const latePage = await late.newPage();
    await joinRoom(latePage, roomId);
    await expect
        .poll(async () => (await state(latePage)).currentTime, { timeout: TIMEOUTS.playback })
        .toBeGreaterThan(8);

    await control.close();
    await late.close();
    await viewer.close();
});

test('a finished clip advances both clients to the next item', async ({ page, browser }) => {
    const roomId = await createRandomRoom(page);
    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);

    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 1);
    await expectMedia(viewerPage);

    await togglePlayback(page);

    // The 3 s clip ends; the room advances to the 15 s one on both pages.
    await expect
        .poll(async () => (await mediaState(viewerPage))?.src ?? '', { timeout: 30_000 })
        .toContain('/cors/long.webm');
    await expect
        .poll(async () => (await mediaState(page))?.src ?? '', { timeout: TIMEOUTS.playback })
        .toContain('/cors/long.webm');
    await expect(page.getByLabel('playlist').locator('li.playlist-row').nth(0)).toContainText(
        'cors/long.webm',
    );

    // Both pages play the next item without a click: unpaused and advancing.
    for (const target of [viewerPage, page]) {
        await expect
            .poll(async () => (await mediaState(target))?.paused ?? true, {
                timeout: TIMEOUTS.playback,
            })
            .toBe(false);
        const before = (await mediaState(target))?.currentTime ?? 0;
        await expect
            .poll(async () => (await mediaState(target))?.currentTime ?? 0, {
                timeout: TIMEOUTS.playback,
            })
            .toBeGreaterThan(before + 0.3);
    }

    await viewer.close();
});

import { type Browser, type BrowserContext, type Page, expect, test } from '@playwright/test';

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

type PlayerPage = Parameters<typeof mediaState>[0];

/** Player state of one page, waiting for the media element to exist. */
async function state(page: PlayerPage) {
    await expect
        .poll(async () => (await mediaState(page)) !== null, { timeout: TIMEOUTS.playback })
        .toBe(true);
    const value = await mediaState(page);
    expect(value).not.toBeNull();
    return value as NonNullable<typeof value>;
}

async function expectPausedState(page: PlayerPage, paused: boolean): Promise<void> {
    await expect
        .poll(async () => (await mediaState(page))?.paused ?? true, { timeout: TIMEOUTS.playback })
        .toBe(paused);
}

async function expectTimeAbove(page: PlayerPage, seconds: number): Promise<void> {
    await expect
        .poll(async () => (await state(page)).currentTime, { timeout: TIMEOUTS.playback })
        .toBeGreaterThan(seconds);
}

async function expectSrcContains(
    page: PlayerPage,
    fragment: string,
    timeoutMs: number,
): Promise<void> {
    await expect
        .poll(async () => (await mediaState(page))?.src ?? '', { timeout: timeoutMs })
        .toContain(fragment);
}

/** The page's current time keeps moving past where it started. */
async function expectAdvancing(page: PlayerPage): Promise<void> {
    const before = (await mediaState(page))?.currentTime ?? 0;
    await expect
        .poll(async () => (await mediaState(page))?.currentTime ?? 0, {
            timeout: TIMEOUTS.playback,
        })
        .toBeGreaterThan(before + 0.3);
}

interface SyncRoom {
    roomId: string;
    viewer: BrowserContext;
    viewerPage: PlayerPage;
}

/** Owner page with a joined viewer, one long item queued on both. */
async function openSyncRoom(page: Page, browser: Browser): Promise<SyncRoom> {
    const roomId = await createRandomRoom(page);
    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    await expectMedia(viewerPage);
    return { roomId, viewer, viewerPage };
}

/** Play, then pause, on the owner page: the viewer follows each one. */
async function expectTransportSyncs(ownerPage: Page, viewerPage: PlayerPage): Promise<void> {
    // Play: the viewer's element follows without a local gesture.
    await togglePlayback(ownerPage);
    await expectPausedState(viewerPage, false);
    await expectAdvancing(viewerPage);

    // Pause syncs too.
    await togglePlayback(ownerPage);
    await expectPausedState(viewerPage, true);
}

/** Seek from the phone remote: +10 s moves both players to the same spot.
 *  Returns the remote page, which the caller closes at the end. */
async function expectSeekSyncs(
    ownerPage: Page,
    viewerPage: PlayerPage,
    roomId: string,
): Promise<Page> {
    const control = await ownerPage.context().newPage();
    await control.goto(`/room/${roomId}/control`);
    await control.getByTestId('control-seek-forward').click();
    await expectTimeAbove(viewerPage, 8);
    await expectTimeAbove(ownerPage, 8);
    const ownerTime = (await state(ownerPage)).currentTime;
    const viewerTime = (await state(viewerPage)).currentTime;
    expect(Math.abs(ownerTime - viewerTime)).toBeLessThan(1.5);
    return control;
}

/** A viewer who arrives later starts near the room's position. */
async function expectLateJoinSyncs(browser: Browser, roomId: string): Promise<void> {
    const late = await browser.newContext();
    const latePage = await late.newPage();
    await joinRoom(latePage, roomId);
    await expectTimeAbove(latePage, 8);
    await late.close();
}

/** A 3 s item followed by the long one, queued on both clients. */
async function queueShortThenLong(
    page: Page,
    viewerPage: PlayerPage,
    roomId: string,
): Promise<void> {
    await joinRoom(viewerPage, roomId);
    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 1);
    await expectMedia(viewerPage);
}

/** Both pages play the next item without a click: unpaused and advancing. */
async function expectBothPlaying(viewerPage: PlayerPage, ownerPage: Page): Promise<void> {
    for (const target of [viewerPage, ownerPage]) {
        await expectPausedState(target, false);
        await expectAdvancing(target);
    }
}

test('playback syncs between the owner and a viewer, including seek and late join', async ({
    page,
    browser,
}) => {
    const room = await openSyncRoom(page, browser);

    await expectTransportSyncs(page, room.viewerPage);
    const control = await expectSeekSyncs(page, room.viewerPage, room.roomId);
    await expectLateJoinSyncs(browser, room.roomId);

    await control.close();
    await room.viewer.close();
});

test('a finished clip advances both clients to the next item', async ({ page, browser }) => {
    const roomId = await createRandomRoom(page);
    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await queueShortThenLong(page, viewerPage, roomId);

    await togglePlayback(page);

    // The 3 s clip ends; the room advances to the 15 s one on both pages.
    await expectSrcContains(viewerPage, '/cors/long.webm', 30_000);
    await expectSrcContains(page, '/cors/long.webm', TIMEOUTS.playback);

    await expectBothPlaying(viewerPage, page);

    await viewer.close();
});

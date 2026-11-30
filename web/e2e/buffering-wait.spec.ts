import { expect, type Page, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectReady,
    joinRoom,
    mediaState,
    togglePlayback,
} from './support/helpers';

/**
 * Hold every response for `url` in this page's scope until the returned
 * function is called: the media element never gets data, so its player stalls
 * the way a slow origin does, and the presence heartbeat reports `loading`.
 */
async function holdMedia(scope: Pick<Page, 'route'>, url: string): Promise<() => void> {
    let release: () => void = () => {};
    const gate = new Promise<void>((resolve) => {
        release = resolve;
    });
    await scope.route(url, async (route) => {
        await gate;
        await route.continue();
    });
    return release;
}

/** The viewer's own display name as the viewers strip shows it. */
async function ownName(page: Page): Promise<string> {
    const name = await page
        .getByTestId('room-viewers')
        .getByTestId('room-presence-row')
        .filter({ has: page.getByTestId('room-presence-self') })
        .getByTestId('room-presence-name')
        .textContent();
    expect(name?.trim()).toBeTruthy();
    return (name ?? '').trim();
}

/** The buffering-wait toast, when it is showing; its text names the owner. */
function waitNotice(page: Page) {
    return page.getByTestId('buffering-wait-toast');
}

/** The owner's "Play anyway" action on the buffering-wait toast. */
function playAnyway(page: Page) {
    // vue-sonner gives the action button no test hook; it is the toast's only action.
    return waitNotice(page).locator('[data-action]');
}

test('a stalled owner holds the room, and Play anyway resumes it', async ({ page, browser }) => {
    const roomId = await createRandomRoom(page);
    const release = await holdMedia(page, MEDIA.long);
    const viewer = await browser.newContext();
    try {
        const viewerPage = await viewer.newPage();
        await joinRoom(viewerPage, roomId);

        await addMedia(page, MEDIA.long);
        await expectReady(page, 0);
        const owner = await ownName(page);

        // Play while the owner's element still has no data: the room starts,
        // the owner's stall holds it, and every viewer is told who it waits for.
        await togglePlayback(page);
        await expect(waitNotice(viewerPage)).toContainText(owner, {
            timeout: TIMEOUTS.playback,
        });
        await expect
            .poll(async () => (await mediaState(viewerPage))?.paused, {
                timeout: TIMEOUTS.playback,
            })
            .toBe(true);

        // Only the owner gets the release; it resumes and stops waiting.
        await expect(waitNotice(viewerPage)).toHaveCount(1);
        await playAnyway(page).click();
        await expect(waitNotice(viewerPage)).toHaveCount(0, { timeout: TIMEOUTS.playback });
        await expect(playAnyway(page)).toHaveCount(0);
        await expect
            .poll(async () => (await mediaState(viewerPage))?.paused, {
                timeout: TIMEOUTS.playback,
            })
            .toBe(false);
    } finally {
        release();
        await viewer.close();
    }
});

test('a stalled guest does not pause the room for the others', async ({ page, browser }) => {
    const roomId = await createRandomRoom(page);
    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    const release = await holdMedia(viewerPage, MEDIA.long);
    try {
        await joinRoom(viewerPage, roomId);
        await addMedia(page, MEDIA.long);
        await expectReady(page, 0);

        await togglePlayback(page);
        // The owner's clip keeps advancing past the threshold a co-host's
        // stall would have held it at; no notice appears on either side.
        await expect
            .poll(async () => (await mediaState(page))?.currentTime ?? 0, {
                timeout: TIMEOUTS.playback,
            })
            .toBeGreaterThan(1);
        expect((await mediaState(page))?.paused).toBe(false);
        await expect(waitNotice(page)).toHaveCount(0);
        await expect(waitNotice(viewerPage)).toHaveCount(0);
    } finally {
        release();
        await viewer.close();
    }
});

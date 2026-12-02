import { type Browser, type Page, expect, test } from '@playwright/test';

import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectReady,
    joinRoom,
    togglePlayback,
} from './support/helpers';

// Headless Chromium never refuses autoplay here, so the viewer refuses every
// play() the way the autoplay prompt spec does.
function refusedPlay(): Promise<void> {
    const error = new Error('play refused by the test');
    error.name = 'NotAllowedError';
    return Promise.reject(error);
}

function refusePlayInit(): void {
    HTMLMediaElement.prototype.play = refusedPlay;
}

// Fires the error the hls.js binding raises for a fatal load failure: an
// ErrorEvent whose `error.data.response.code` is the HTTP status. An expired
// link answers 409 at the proxy.
function fireHlsFailure(status: number): void {
    const media = document.querySelector('video');
    if (media === null) {
        throw new Error('no video element');
    }
    const failure = { data: { response: { code: status } } };
    media.dispatchEvent(new ErrorEvent('error', { error: failure, message: 'fabricated' }));
}

async function openViewer(page: Page, browser: Browser, refusePlay: boolean): Promise<Page> {
    const roomId = await createRandomRoom(page);
    const context = await browser.newContext();
    const viewer = await context.newPage();
    if (refusePlay) {
        await viewer.addInitScript(refusePlayInit);
    }
    await joinRoom(viewer, roomId);
    return viewer;
}

test('an expired link waits for the server: no error dialog on the viewer', async ({
    page,
    browser,
}) => {
    const viewer = await openViewer(page, browser, false);
    await addMedia(page, MEDIA.shortGeneric);
    await expectReady(page, 0);

    await viewer.evaluate(fireHlsFailure, 409);

    await expect(viewer.getByRole('alertdialog')).toHaveCount(0);
    await viewer.waitForTimeout(1000);
    await expect(viewer.getByRole('alertdialog')).toHaveCount(0);
    await viewer.context().close();
});

test('a real load failure shows the error dialog, with no prompt over it', async ({
    page,
    browser,
}) => {
    const viewer = await openViewer(page, browser, true);
    await addMedia(page, MEDIA.broken);

    await expect(viewer.getByRole('alertdialog')).toBeVisible({ timeout: TIMEOUTS.playback });
    await togglePlayback(page);

    await expect(viewer.getByRole('alertdialog')).toBeVisible();
    await expect(viewer.getByTestId('click-to-play-prompt')).toHaveCount(0);
    await viewer.context().close();
});

import { expect, type Page, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectReady,
    joinRoom,
    togglePlayback,
} from './support/helpers';

// Headless Chromium never refuses autoplay here (the config allows it), so the
// refusal is simulated on the viewer: every play() rejects with NotAllowedError
// and counts. The owner's own click is a user gesture and is not refused, so
// only the viewer's room-driven play reaches the prompt. With `grantAutoplay`,
// the Permissions API reports `autoplay` granted, which the browser does not do
// on its own (it rejects the name).
async function refusePlay(page: Page, grantAutoplay: boolean): Promise<void> {
    await page.addInitScript((grant: boolean) => {
        const counter = window as unknown as { __autoplayAttempts?: number };
        counter.__autoplayAttempts = 0;
        HTMLMediaElement.prototype.play = function play(): Promise<void> {
            counter.__autoplayAttempts = (counter.__autoplayAttempts ?? 0) + 1;
            const error = new Error('play refused by the test');
            error.name = 'NotAllowedError';
            return Promise.reject(error);
        };
        if (grant) {
            const permissions = navigator.permissions;
            const original = permissions.query.bind(permissions);
            // `autoplay` is not in the PermissionName typings, so widen the descriptor.
            permissions.query = (descriptor: { name: string }) =>
                descriptor.name === 'autoplay'
                    ? Promise.resolve({ state: 'granted' } as PermissionStatus)
                    : original(descriptor as PermissionDescriptor);
        }
    }, grantAutoplay);
}

function attempts(page: Page): Promise<number> {
    return page.evaluate(
        () => (window as unknown as { __autoplayAttempts?: number }).__autoplayAttempts ?? 0,
    );
}

test('shows the click-to-play prompt when no autoplay signal exists and play is refused', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);
    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await refusePlay(viewerPage, false);
    await joinRoom(viewerPage, roomId);

    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);
    await togglePlayback(page);

    await expect(viewerPage.getByRole('button', { name: 'Click to play' })).toBeVisible({
        timeout: TIMEOUTS.playback,
    });
    await viewer.close();
});

test('skips the click-to-play prompt when the permission reports autoplay granted', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);
    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await refusePlay(viewerPage, true);
    await joinRoom(viewerPage, roomId);

    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);
    await togglePlayback(page);

    // The first attempt, the muted retry and the allowed retry: three refusals.
    await expect
        .poll(() => attempts(viewerPage), { timeout: TIMEOUTS.playback })
        .toBeGreaterThanOrEqual(3);
    await expect(viewerPage.getByRole('button', { name: 'Click to play' })).toHaveCount(0);
    await viewer.close();
});

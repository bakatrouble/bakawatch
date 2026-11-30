import { type Browser, type BrowserContext, type Page, expect, test } from '@playwright/test';

import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    authDialog,
    createRandomRoom,
    expectReady,
    togglePlayback,
} from './support/helpers';

async function signUpThroughAuthDialog(page: Page): Promise<void> {
    const dialog = authDialog(page);
    await expect(dialog).toBeVisible({ timeout: TIMEOUTS.ui });

    // The sign-in form switches to the sign-up form from its footer link.
    await dialog.getByTestId('auth-switch').click();

    const username = `modal-${Date.now().toString(36)}`;
    await dialog.getByTestId('auth-username-input').fill(username);
    await dialog.getByTestId('auth-password-input').fill('e2e-password-123');
    await dialog.getByTestId('auth-submit').click();

    await expect(dialog).toBeHidden({ timeout: TIMEOUTS.ui });
}

async function expectFollowsRoomSource(page: Page): Promise<void> {
    await expect
        .poll(
            async () =>
                await page.evaluate(() => document.querySelector('video')?.currentSrc ?? ''),
            { timeout: TIMEOUTS.resolve },
        )
        .toContain('/cors/long.webm');
}

async function expectPlaysAlong(page: Page): Promise<void> {
    await expect
        .poll(
            async () =>
                await page.evaluate(() => {
                    const video = document.querySelector('video');
                    return video === null ? null : video.paused;
                }),
            { timeout: TIMEOUTS.playback },
        )
        .toBe(false);
}

async function openRoomPage(
    browser: Browser,
    roomId: string,
    kind: 'player' | 'embed',
): Promise<{ context: BrowserContext; page: Page }> {
    const context = await browser.newContext();
    const page = await context.newPage();
    await page.goto(`/room/${roomId}/${kind}`);
    await expectFollowsRoomSource(page);
    return { context, page };
}

test('the room header auth modal switches modes and returns to the room', async ({ page }) => {
    const roomId = await createRandomRoom(page);

    await page.getByTestId('header-login-button').click();
    await signUpThroughAuthDialog(page);
    await expect(page).toHaveURL(new RegExp(`/room/${roomId}$`));
});

test('/docs redirects to the scalar REST browser', async ({ page }) => {
    await page.goto('/docs');
    await expect(page).toHaveURL(/\/docs\/scalar\/rest$/);
});

test('the player and embed pages follow the room playback state', async ({ page, browser }) => {
    const roomId = await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);

    const player = await openRoomPage(browser, roomId, 'player');
    const embed = await openRoomPage(browser, roomId, 'embed');

    // The owner starts playback; both reference pages play along.
    await togglePlayback(page);
    for (const target of [player.page, embed.page]) {
        await expectPlaysAlong(target);
    }

    await player.context.close();
    await embed.context.close();
});

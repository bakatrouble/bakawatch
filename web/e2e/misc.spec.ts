import { expect, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    authDialog,
    createRandomRoom,
    expectReady,
    togglePlayback,
} from './support/helpers';

test('the room header auth modal switches modes and returns to the room', async ({ page }) => {
    const roomId = await createRandomRoom(page);

    await page.getByTestId('header-login-button').click();
    const dialog = authDialog(page);
    await expect(dialog).toBeVisible({ timeout: TIMEOUTS.ui });

    // The sign-in form switches to the sign-up form from its footer link.
    await dialog.getByTestId('auth-switch').click();

    const username = `modal-${Date.now().toString(36)}`;
    await dialog.getByTestId('auth-username-input').fill(username);
    await dialog.getByTestId('auth-password-input').fill('e2e-password-123');
    await dialog.getByTestId('auth-submit').click();

    await expect(dialog).toBeHidden({ timeout: TIMEOUTS.ui });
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

    const playerPage = await browser.newContext();
    const player = await playerPage.newPage();
    await player.goto(`/room/${roomId}/player`);
    await expect
        .poll(
            async () =>
                await player.evaluate(() => document.querySelector('video')?.currentSrc ?? ''),
            { timeout: TIMEOUTS.resolve },
        )
        .toContain('/cors/long.webm');

    const embedContext = await browser.newContext();
    const embed = await embedContext.newPage();
    await embed.goto(`/room/${roomId}/embed`);
    await expect
        .poll(
            async () =>
                await embed.evaluate(() => document.querySelector('video')?.currentSrc ?? ''),
            { timeout: TIMEOUTS.resolve },
        )
        .toContain('/cors/long.webm');

    // The owner starts playback; both reference pages play along.
    await togglePlayback(page);
    for (const target of [player, embed]) {
        await expect
            .poll(
                async () =>
                    await target.evaluate(() => {
                        const video = document.querySelector('video');
                        return video === null ? null : video.paused;
                    }),
                { timeout: TIMEOUTS.playback },
            )
            .toBe(false);
    }

    await playerPage.close();
    await embedContext.close();
});

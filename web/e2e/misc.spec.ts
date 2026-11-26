import { expect, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, expectReady } from './support/helpers';

test('the "Will it play?" tester reports the fixture and a non-media URL', async ({ page }) => {
    await page.goto('/');
    const tester = page.getByLabel('check a media url');
    const input = tester.getByRole('textbox', { name: 'media url', exact: true });

    await input.fill(MEDIA.short);
    await tester.getByRole('button', { name: 'Check' }).click();
    await expect(tester.getByText(/Playable:/)).toBeVisible({ timeout: TIMEOUTS.resolve });

    await input.fill(MEDIA.notMedia);
    await tester.getByRole('button', { name: 'Check' }).click();
    await expect(tester.getByText(/Not playable/)).toBeVisible({ timeout: TIMEOUTS.resolve });
});

test('the room header auth modal switches modes and returns to the room', async ({ page }) => {
    const roomId = await createRandomRoom(page);

    await page.getByRole('button', { name: 'Log in' }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog.getByRole('heading', { name: 'Log in' })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });

    await dialog.getByRole('button', { name: 'Register', exact: true }).click();
    await expect(dialog.getByRole('heading', { name: 'Register' })).toBeVisible();

    const username = `modal-${Date.now().toString(36)}`;
    await dialog.getByRole('textbox', { name: /^Username/ }).fill(username);
    await dialog.getByRole('textbox', { name: /^Password \(min/ }).fill('e2e-password-123');
    await dialog.getByRole('button', { name: 'Register', exact: true }).click();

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
    await page.locator('[data-click-layer]').first().click({ force: true });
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

// The server refuses a join to a room that does not exist (room_not_found);
// the page says so and returns to the landing page (SYNC-308). The room shell
// renders for a moment before the refusal arrives, so the test waits for the
// outcome, not for that transient shell.
test('a room page for an unknown slug says the room does not exist and returns home', async ({
    page,
}) => {
    await page.goto(`/room/never-created-${Date.now().toString(36)}`);
    await expect(page.getByText('This room does not exist.', { exact: true })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await expect(page).toHaveURL(/\/$/, { timeout: TIMEOUTS.ui });
});

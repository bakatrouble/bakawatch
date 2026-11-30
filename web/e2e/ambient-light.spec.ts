// Ambient light: a per-device setting. On by default; Off removes the glow from
// the open room at once, the choice persists across reloads, and turning it back
// on mounts the glow again. A source the browser will not let us read (a
// cross-origin clip without CORS) keeps playing.
import { expect, type Page, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import {
    AMBIENT_LIGHT_KEY,
    addMedia,
    createRandomRoom,
    expectMedia,
    expectPlaying,
    expectReady,
    mediaState,
    togglePlayback,
} from './support/helpers';

function settingsDialog(page: Page) {
    return page.getByTestId('settings-dialog');
}

async function chooseAmbient(page: Page, label: 'On' | 'Off'): Promise<void> {
    await page.getByTestId('account-preferences').click();
    const dialog = settingsDialog(page);
    await expect(dialog).toBeVisible({ timeout: TIMEOUTS.ui });
    const box = dialog
        .getByTestId('settings-ambient-light-group')
        .getByTestId('settings-ambient-light-enabled');
    await box.getByRole('checkbox').setChecked(label === 'On');
    await dialog.getByTestId('settings-done').click();
    await expect(dialog).toBeHidden();
}

test('Off removes the glow without a reload and stays off across one', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    await expectMedia(page);

    // On by default: no stored choice, and the glow layers are mounted.
    expect(await page.evaluate((key) => localStorage.getItem(key), AMBIENT_LIGHT_KEY)).toBeNull();
    await expect(page.locator('.room-ambient-outer canvas')).toHaveCount(2);
    await expect(page.locator('.room-stage')).toHaveAttribute('data-ambient', 'on');

    await togglePlayback(page);
    await expectPlaying(page);

    // Off applies to the open room at once.
    await chooseAmbient(page, 'Off');
    await expect(page.locator('.room-ambient')).toHaveCount(0);
    await expect(page.locator('.room-stage')).toHaveAttribute('data-ambient', 'off');
    expect(await page.evaluate((key) => localStorage.getItem(key), AMBIENT_LIGHT_KEY)).toBe('off');

    // It stays off across a reload.
    await page.reload();
    await expect(page.locator('.room-stage')).toBeVisible({ timeout: TIMEOUTS.ui });
    await expect(page.locator('.room-ambient')).toHaveCount(0);

    // Back on, again without a reload, and playback carries on.
    await chooseAmbient(page, 'On');
    await expect(page.locator('.room-ambient-outer canvas')).toHaveCount(2);
    // The room kept playing across the reload (the clip is still running
    // unless it has ended), so press play only when the element is paused.
    await expectMedia(page);
    if ((await mediaState(page))?.paused) {
        await togglePlayback(page);
    }
    await expectPlaying(page);
});

test('a cross-origin clip without CORS still plays with the glow enabled', async ({ page }) => {
    // A direct item from a host without CORS headers: the player asks for it in
    // CORS mode, the host refuses, and the source is retried plainly. Playback
    // works even though the frames cannot be read for the glow.
    await createRandomRoom(page);
    await addMedia(page, MEDIA.shortNoCors);
    await expectReady(page, 0);
    await expectMedia(page);
    await togglePlayback(page);
    await expectPlaying(page);

    // The refused CORS load is retried without the attribute.
    await expect
        .poll(() => page.evaluate(() => document.querySelector('video')?.crossOrigin ?? null), {
            timeout: TIMEOUTS.playback,
        })
        .toBeNull();
    const before = (await mediaState(page))?.currentTime ?? 0;
    await expect
        .poll(async () => (await mediaState(page))?.currentTime ?? 0, {
            timeout: TIMEOUTS.playback,
        })
        .toBeGreaterThan(before + 0.3);
});

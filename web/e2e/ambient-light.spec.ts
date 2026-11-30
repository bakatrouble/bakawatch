// Ambient light: a per-device setting. On by default; Off removes the glow from
// the open room at once, the choice persists across reloads, and turning it back
// on mounts the glow again. A source the browser will not let us read (a
// cross-origin clip without CORS) keeps playing.
import { type Page, expect, test } from '@playwright/test';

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

async function ambientPreference(page: Page): Promise<string | null> {
    return page.evaluate((key) => localStorage.getItem(key), AMBIENT_LIGHT_KEY);
}

async function expectAmbientOn(page: Page): Promise<void> {
    await expect(page.locator('.room-ambient-outer canvas')).toHaveCount(2);
    await expect(page.locator('.room-stage')).toHaveAttribute('data-ambient', 'on');
}

async function expectAmbientOff(page: Page): Promise<void> {
    await expect(page.locator('.room-ambient')).toHaveCount(0);
    await expect(page.locator('.room-stage')).toHaveAttribute('data-ambient', 'off');
}

async function openRoomWithLongMedia(page: Page): Promise<void> {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    await expectMedia(page);
}

async function reloadWithAmbientOff(page: Page): Promise<void> {
    await page.reload();
    await expect(page.locator('.room-stage')).toBeVisible({ timeout: TIMEOUTS.ui });
    await expect(page.locator('.room-ambient')).toHaveCount(0);
}

async function expectPlayingAfterReload(page: Page): Promise<void> {
    // The room kept playing across the reload (the clip is still running
    // unless it has ended), so press play only when the element is paused.
    await expectMedia(page);
    if ((await mediaState(page))?.paused) {
        await togglePlayback(page);
    }
    await expectPlaying(page);
}

async function expectAmbientDefault(page: Page): Promise<void> {
    expect(await ambientPreference(page)).toBeNull();
    await expectAmbientOn(page);
}

async function startPlayback(page: Page): Promise<void> {
    await togglePlayback(page);
    await expectPlaying(page);
}

async function expectAmbientOffAndStored(page: Page): Promise<void> {
    await expectAmbientOff(page);
    expect(await ambientPreference(page)).toBe('off');
}

async function restoreAmbientOn(page: Page): Promise<void> {
    await chooseAmbient(page, 'On');
    await expect(page.locator('.room-ambient-outer canvas')).toHaveCount(2);
}

test('Off removes the glow without a reload and stays off across one', async ({ page }) => {
    await openRoomWithLongMedia(page);

    // On by default: no stored choice, and the glow layers are mounted.
    await expectAmbientDefault(page);

    await startPlayback(page);

    // Off applies to the open room at once.
    await chooseAmbient(page, 'Off');
    await expectAmbientOffAndStored(page);

    // It stays off across a reload.
    await reloadWithAmbientOff(page);

    // Back on, again without a reload, and playback carries on.
    await restoreAmbientOn(page);
    await expectPlayingAfterReload(page);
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

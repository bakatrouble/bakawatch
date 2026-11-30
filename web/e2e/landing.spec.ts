import { expect, test } from '@playwright/test';

import { createRandomRoom, openRoomSettings, roomIdFromUrl } from './support/helpers';

test('random room button lands on a room owned by the anonymous creator', async ({ page }) => {
    const roomId = await createRandomRoom(page);

    expect(roomId).toMatch(/^[a-z0-9_-]+$/);
    // Owner controls: the playlist add form, the Room settings icon, and Delete room
    // in the settings dialog's Danger zone.
    await expect(page.getByTestId('playlist-media-url-input')).toBeVisible();
    await expect(page.getByTestId('room-sidebar-settings-button')).toBeVisible();
    const settings = await openRoomSettings(page);
    await expect(settings.getByTestId('room-settings-delete-button')).toBeVisible();
});

test('a pasted room link or a bare id opens that room', async ({ page }) => {
    const roomId = await createRandomRoom(page);

    await page.goto('/');
    await page.getByTestId('landing-room-input').fill(`http://127.0.0.1/room/${roomId}`);
    await page.getByTestId('landing-go-button').click();
    await expect(page).toHaveURL(new RegExp(`/room/${roomId}$`));
    expect(roomIdFromUrl(page)).toBe(roomId);

    await page.goto('/');
    await page.getByTestId('landing-room-input').fill(roomId);
    await page.getByTestId('landing-go-button').click();
    await expect(page).toHaveURL(new RegExp(`/room/${roomId}$`));
});

test('an empty room link submission is refused inline', async ({ page }) => {
    await page.goto('/');
    await page.getByTestId('landing-go-button').click();

    await expect(page).toHaveURL(/\/$/);
});

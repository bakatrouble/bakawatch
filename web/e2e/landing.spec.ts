import { expect, test } from '@playwright/test';
import { createRandomRoom, openRoomSettings, roomIdFromUrl } from './support/helpers';

test('random room button lands on a room owned by the anonymous creator', async ({ page }) => {
    const roomId = await createRandomRoom(page);

    expect(roomId).toMatch(/^[a-z0-9_-]+$/);
    // Owner controls: the playlist add form, the Room settings icon, and Delete room
    // in the settings dialog's Danger zone.
    await expect(page.getByRole('textbox', { name: 'media url', exact: true })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Room settings', exact: true })).toBeVisible();
    const settings = await openRoomSettings(page);
    await expect(settings.getByRole('button', { name: 'Delete room', exact: true })).toBeVisible();
});

test('a pasted room link or a bare id opens that room', async ({ page }) => {
    const roomId = await createRandomRoom(page);

    await page.goto('/');
    await page.getByRole('textbox', { name: 'room link' }).fill(`http://127.0.0.1/room/${roomId}`);
    await page.getByRole('button', { name: 'Go' }).click();
    await expect(page).toHaveURL(new RegExp(`/room/${roomId}$`));
    expect(roomIdFromUrl(page)).toBe(roomId);

    await page.goto('/');
    await page.getByRole('textbox', { name: 'room link' }).fill(roomId);
    await page.getByRole('button', { name: 'Go' }).click();
    await expect(page).toHaveURL(new RegExp(`/room/${roomId}$`));
});

test('an empty room link submission is refused inline', async ({ page }) => {
    await page.goto('/');
    await page.getByRole('button', { name: 'Go' }).click();

    await expect(page.getByText('Paste a room link or id first.')).toBeVisible();
    await expect(page).toHaveURL(/\/$/);
});

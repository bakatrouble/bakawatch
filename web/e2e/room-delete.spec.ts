import { type Browser, type Locator, type Page, expect, test } from '@playwright/test';

import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectReady,
    joinRoom,
    openDeleteRoomDialog,
    registerViaApi,
    uniqueTag,
} from './support/helpers';

/** Create a permanent room with a custom slug as a logged-in owner. */
async function createSlugRoom(page: Parameters<typeof createRandomRoom>[0], slug: string) {
    await registerViaApi(page.context());
    await page.goto('/');
    await page.getByTestId('landing-room-input').fill(slug);
    await page.getByTestId('landing-go-button').click();
    await expect(page).toHaveURL(new RegExp(`/room/${slug}$`), { timeout: TIMEOUTS.ui });
    await expect(page.getByTestId('playlist-media-url-input')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
}

async function createRoomWithViewer(page: Page, browser: Browser, roomId: string) {
    await createSlugRoom(page, roomId);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);

    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);
    await expectReady(viewerPage, 0);
    return { viewer, viewerPage };
}

async function confirmDeleteWithSlug(page: Page, dialog: Locator, roomId: string): Promise<void> {
    const confirm = dialog.getByTestId('room-delete-confirm');
    await expect(confirm).toBeDisabled();

    const slugInput = dialog.getByTestId('room-delete-slug');
    await slugInput.fill('not-the-slug');
    await expect(confirm).toBeDisabled();

    await slugInput.fill(roomId);
    await expect(confirm).toBeEnabled();
    await confirm.click();
    await expect(page).toHaveURL(/\/$/, { timeout: TIMEOUTS.ui });
}

async function expectRoomRemoved(page: Page, viewerPage: Page, roomId: string): Promise<void> {
    // The other tab is told by room:deleted, shows the reason as a toast, and
    // leaves the room too.
    await expect(viewerPage).toHaveURL(/\/$/, { timeout: TIMEOUTS.ui });
    await expect(viewerPage.getByTestId('room-deleted-toast')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });

    // The slug no longer resolves: reopening it says the room does not exist.
    // The join is refused as room_not_found and the room is not recreated.
    await page.goto(`/room/${roomId}`);
    await expect(page.getByTestId('room-not-found-toast')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await expect(page).toHaveURL(/\/$/, { timeout: TIMEOUTS.ui });
    await expect(page.getByTestId('room-player')).toHaveCount(0);
}

test('room deletion needs the typed slug and removes the room for everyone', async ({
    page,
    browser,
}) => {
    const roomId = uniqueTag('delete-me');
    const { viewer, viewerPage } = await createRoomWithViewer(page, browser, roomId);

    const dialog = await openDeleteRoomDialog(page);
    await confirmDeleteWithSlug(page, dialog, roomId);
    await expectRoomRemoved(page, viewerPage, roomId);

    await viewer.close();
});

test('a randomly created room can be deleted with its slug confirmation', async ({ page }) => {
    const roomId = await createRandomRoom(page);
    await expect(page.locator('.room-layout')).toBeVisible({ timeout: TIMEOUTS.ui });
    const dialog = await openDeleteRoomDialog(page);
    const confirm = dialog.getByTestId('room-delete-confirm');

    await expect(confirm).toBeDisabled();
    await dialog.getByTestId('room-delete-slug').fill(roomId);
    await expect(confirm).toBeEnabled();
    await confirm.click();
    await expect(page).toHaveURL(/\/$/, { timeout: TIMEOUTS.ui });
});

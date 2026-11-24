import { expect, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectReady,
    joinRoom,
    registerViaApi,
    uniqueTag,
} from './support/helpers';

/** Create a permanent room with a custom slug as a logged-in owner. */
async function createSlugRoom(page: Parameters<typeof createRandomRoom>[0], slug: string) {
    await registerViaApi(page.context());
    await page.goto('/');
    await page.getByRole('textbox', { name: 'custom slug' }).fill(slug);
    await page.getByRole('button', { name: 'Create', exact: true }).click();
    await expect(page).toHaveURL(new RegExp(`/room/${slug}$`), { timeout: TIMEOUTS.ui });
    await expect(page.getByRole('textbox', { name: 'media url', exact: true })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
}

test('room deletion needs the typed slug and removes the room for everyone', async ({
    page,
    browser,
}) => {
    const roomId = uniqueTag('delete-me');
    await createSlugRoom(page, roomId);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);

    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);
    await expectReady(viewerPage, 0);

    await page.getByRole('button', { name: 'Delete room' }).click();
    const dialog = page.getByRole('dialog', { name: /Delete room/ });
    const confirm = dialog.getByRole('button', { name: 'Delete room' });
    await expect(dialog).toBeVisible({ timeout: TIMEOUTS.ui });
    await expect(confirm).toBeDisabled();

    const slugInput = dialog.getByRole('textbox', { name: 'confirm slug' });
    await slugInput.fill('not-the-slug');
    await expect(confirm).toBeDisabled();

    await slugInput.fill(roomId);
    await expect(confirm).toBeEnabled();
    await confirm.click();

    await expect(page).toHaveURL(/\/$/, { timeout: TIMEOUTS.ui });
    // The other tab is told by room:deleted and leaves the room too.
    await expect(viewerPage).toHaveURL(/\/$/, { timeout: TIMEOUTS.ui });

    // The slug no longer resolves to the old room.
    await page.goto(`/room/${roomId}`);
    await expect(page.getByLabel('playlist')).toContainText('No items yet.', {
        timeout: TIMEOUTS.ui,
    });

    await viewer.close();
});

// Known bug: a room created with the landing page's random-room button keeps an
// empty `room.id`/`room.slug` in the room page (Room.vue adopts the new slug in
// the URL but never in `room`), so the header title loses the slug, the delete
// dialog compares against an empty confirmation, and the request goes to
// `DELETE /api/rooms/` and answers 404.
test.fixme('a randomly created room can be deleted with its slug confirmation', async ({
    page,
}) => {
    const roomId = await createRandomRoom(page);
    await page.getByRole('button', { name: 'Delete room' }).click();
    const dialog = page.getByRole('dialog', { name: /Delete room/ });
    const confirm = dialog.getByRole('button', { name: 'Delete room' });

    await expect(confirm).toBeDisabled();
    await dialog.getByRole('textbox', { name: 'confirm slug' }).fill(roomId);
    await expect(confirm).toBeEnabled();
    await confirm.click();
    await expect(page).toHaveURL(/\/$/, { timeout: TIMEOUTS.ui });
});

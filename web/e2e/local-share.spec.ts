import { type Page, expect, test } from '@playwright/test';

import { CLIP_FILES, TIMEOUTS } from './support/config';
import {
    createRandomRoom,
    expectPlaying,
    expectReady,
    joinRoom,
    togglePlayback,
} from './support/helpers';

// Headless Chromium exposes showOpenFilePicker; remove it so the share
// button uses the documented <input type="file"> fallback, which Playwright
// can drive with a real file chooser.
async function useFileInputFallback(page: Page): Promise<void> {
    await page.addInitScript(() => {
        Reflect.deleteProperty(window, 'showOpenFilePicker');
    });
    await page.reload();
    await expect(page.getByTestId('playlist-panel')).toBeVisible({ timeout: TIMEOUTS.ui });
}

async function shareShortClip(page: Page): Promise<void> {
    const chooser = page.waitForEvent('filechooser');
    await page.getByTestId('playlist-share-local-file').click();
    await (await chooser).setFiles(CLIP_FILES.short);
}

async function expectGuestSeesNoUnauthorized(page: Page, guest: Page): Promise<void> {
    await togglePlayback(page);
    await expectPlaying(guest);
    // Server-defined error: must never appear on either page.
    // oxlint-disable-next-line e2e/no-content-assertions -- server-defined error that must never appear
    await expect(guest.getByText('Unauthorized.')).toHaveCount(0);
    // oxlint-disable-next-line e2e/no-content-assertions -- server-defined error that must never appear
    await expect(page.getByText('Unauthorized.')).toHaveCount(0);
}

test('sharing a local file queues it through the REST local-media route', async ({ page }) => {
    const roomId = await createRandomRoom(page);
    await useFileInputFallback(page);

    const addLocal = page.waitForResponse(
        (response) =>
            response.url().includes(`/api/rooms/${roomId}/playlist/items/local`) &&
            response.request().method() === 'POST',
    );
    await shareShortClip(page);

    const response = await addLocal;
    expect(response.status()).toBe(201);
    const body = (await response.json()) as { ingestStatus: string; sourceUrl: string };
    expect(body.sourceUrl).toBe('');

    // The provider answers local-media:ready over the socket right after the
    // add, so the row leaves `resolving`; the relay of the bytes is what the
    // viewer capability would gate, not this transition.
    await expectReady(page, 0);
});

// Reads for the owner's file go to the owner's sockets only. A guest who
// plays the file must never answer a read itself, so no Unauthorized toast
// appears on the guest's page.
test('a guest playing a shared local file sees no Unauthorized toast', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);
    await useFileInputFallback(page);
    await shareShortClip(page);
    await expectReady(page, 0);

    const guestContext = await browser.newContext();
    const guest = await guestContext.newPage();
    await joinRoom(guest, roomId);
    await expectReady(guest, 0);

    await expectGuestSeesNoUnauthorized(page, guest);
    await guestContext.close();
});

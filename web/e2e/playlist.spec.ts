import { expect, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectErrorRow,
    expectMedia,
    expectReady,
    joinRoom,
    playlistRows,
} from './support/helpers';

test('an added URL becomes a ready playlist item with a player source', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);
    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);

    await addMedia(page, MEDIA.short);
    const row = await expectReady(page, 0);
    await expect(row).toContainText('cors/short.webm');

    // The player took the fixture URL as its source.
    const state = await expectMedia(page);
    expect(state?.src).toContain('/cors/short.webm');

    // The second viewer sees the row from the room:snapshot fan-out.
    await expectReady(viewerPage, 0);
    await expect(viewerPage.getByLabel('playlist')).toContainText('cors/short.webm');
});

test('the local fixture URL is stored as the playable URL (direct plan)', async ({ page }) => {
    await createRandomRoom(page);
    // No CORS headers are needed: the resolver's native fast path plays a
    // direct-extension URL straight from the fixture host.
    const responsePromise = page.waitForResponse(
        (response) =>
            response.url().includes('/playlist/items') && response.request().method() === 'POST',
    );
    await addMedia(page, MEDIA.shortNoCors);
    const response = await responsePromise;
    expect(response.status()).toBe(201);
    const body = (await response.json()) as { ingestStatus: string; playableUrl: string };
    expect(body.ingestStatus).toBe('ready');
    expect(body.playableUrl).toContain('/no-cors/short.webm');

    const state = await expectMedia(page);
    expect(state?.src).toContain('/no-cors/short.webm');
});

test('a URL the resolver rejects ends in error with a retry action', async ({ page }) => {
    await createRandomRoom(page);
    // Progressive MPEG-TS is refused before any fetch, so the failure is
    // deterministic and does not depend on network or extractor behavior.
    await addMedia(page, MEDIA.unsupported);
    const row = await expectErrorRow(page, 0);
    await expect(row).toContainText('MPEG-TS');

    const retry = page.waitForResponse(
        (response) => response.url().includes('/retry') && response.request().method() === 'POST',
    );
    await row.getByLabel('retry').click();
    expect((await retry).ok()).toBe(true);
});

test('remove and skip act on the queue without disturbing the playing item', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 1);

    const rows = playlistRows(page);
    await expect(rows.nth(0)).toHaveClass(/playlist-row-current/);
    await expect(rows.nth(0)).toContainText('cors/short.webm');

    // Removing the later item leaves the head alone.
    await rows.nth(1).getByLabel('remove').click();
    await expect(rows).toHaveCount(1, { timeout: TIMEOUTS.ui });
    await expect(rows.nth(0)).toHaveClass(/playlist-row-current/);
    await expect(rows.nth(0)).toContainText('cors/short.webm');

    // Skip is pointless with a single item.
    await expect(rows.nth(0).getByLabel('skip')).toBeDisabled();

    await addMedia(page, MEDIA.long);
    await expectReady(page, 1);
    await expect(rows.nth(0).getByLabel('skip')).toBeEnabled();
    await rows.nth(0).getByLabel('skip').click();
    await expect(rows.nth(0)).toContainText('cors/long.webm', { timeout: TIMEOUTS.ui });
    await expect(rows.nth(0)).toHaveClass(/playlist-row-current/);
});

test('the logs tab records the playlist actions', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 1);
    await playlistRows(page).nth(1).getByLabel('remove').click();
    await expect(playlistRows(page)).toHaveCount(1, { timeout: TIMEOUTS.ui });

    await page.getByRole('button', { name: 'Logs' }).click();
    const log = page.getByLabel('action log', { exact: true });
    await expect(log).toContainText('Media added', { timeout: TIMEOUTS.ui });
    await expect(log).toContainText('Item removed');
});

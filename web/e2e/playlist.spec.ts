import { expect, test } from '@playwright/test';
import { CLIP_FILES, MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectErrorRow,
    expectMedia,
    expectPlaying,
    expectReady,
    joinRoom,
    playlistRows,
    routeAuthor,
    setFixtureStatus,
    togglePlayback,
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

test('an extensionless URL takes the generic extractor and a minted relay URL', async ({
    page,
}) => {
    await createRandomRoom(page);
    // No media extension: the native fast path cannot resolve it, so yt-dlp's
    // generic extractor does. The loopback fixture host is a relay plan, and
    // the REST add mints the playable URL before storing it.
    const responsePromise = page.waitForResponse(
        (response) =>
            response.url().includes('/playlist/items') && response.request().method() === 'POST',
    );
    await addMedia(page, MEDIA.shortGeneric);
    const response = await responsePromise;
    expect(response.status()).toBe(201);
    const body = (await response.json()) as {
        ingestStatus: string;
        playbackMode: string;
        sourceUrl: string;
        playableUrl: string;
    };
    expect(body.ingestStatus).toBe('ready');
    expect(body.playbackMode).toBe('relay');
    expect(body.sourceUrl).toBe(MEDIA.shortGeneric);
    // Minted same-origin proxy URL, never the raw upstream URL.
    expect(body.playableUrl).toContain('/api/media/proxy/');
    expect(body.playableUrl).not.toContain('/no-cors/generic');

    const row = await expectReady(page, 0);
    await expect(row).toContainText('/no-cors/generic');

    const state = await expectMedia(page);
    expect(state?.src).toContain('/api/media/proxy/');
    expect(state?.src).not.toContain('/no-cors/generic');

    // The minted URL really serves the clip: the clock advances.
    await togglePlayback(page);
    await expectPlaying(page);
});

test('retrying a generic URL that first answered 404 reaches ready and plays', async ({ page }) => {
    const path = '/no-cors/generic-retry';
    // This path is this test's own, so the override cannot race a parallel test.
    await setFixtureStatus(path, 404);
    await createRandomRoom(page);
    await addMedia(page, MEDIA.retryGeneric);

    const failed = await expectErrorRow(page, 0);
    await expect(failed).toContainText('/no-cors/generic-retry');

    await setFixtureStatus(path, 200);
    const retry = page.waitForResponse(
        (response) => response.url().includes('/retry') && response.request().method() === 'POST',
    );
    await failed.getByLabel('retry').click();
    expect((await retry).ok()).toBe(true);

    const row = await expectReady(page, 0);
    await expect(row).toContainText('/no-cors/generic-retry');
    const state = await expectMedia(page);
    expect(state?.src).toContain('/api/media/proxy/');
    expect(state?.src).not.toContain('/no-cors/generic-retry');

    await togglePlayback(page);
    await expectPlaying(page);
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

test('a row and the room header link to the original URL; a local file has no link', async ({
    page,
}) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    const row = await expectReady(page, 0);

    // The row's URL text is a new-tab link to the URL the user added.
    const rowLink = row.getByRole('link', { name: /cors\/short\.webm/ });
    await expect(rowLink).toHaveAttribute('href', MEDIA.short);
    await expect(rowLink).toHaveAttribute('target', '_blank');
    await expect(rowLink).toHaveAttribute('rel', 'noopener noreferrer');
    await expect(rowLink).toHaveAttribute('title', MEDIA.short);
    // The copy button stays next to it.
    await expect(row.getByRole('button', { name: 'Copy media URL' })).toBeVisible();

    // The header's media name links to the current item's original URL.
    const headerLink = page.locator('.room-header-media-link');
    await expect(headerLink).toHaveAttribute('href', MEDIA.short);
    await expect(headerLink).toHaveAttribute('target', '_blank');
    await expect(headerLink).toContainText('short.webm');

    // A local file has no original, so its row has no link.
    await page.addInitScript(() => {
        Reflect.deleteProperty(window, 'showOpenFilePicker');
    });
    await page.reload();
    await expect(page.getByLabel('playlist')).toBeVisible({ timeout: TIMEOUTS.ui });
    const chooser = page.waitForEvent('filechooser');
    await page.getByRole('button', { name: 'Share Local File' }).click();
    await (await chooser).setFiles(CLIP_FILES.short);
    const localRow = await expectReady(page, 1);
    await expect(localRow.getByRole('link')).toHaveCount(0);
    await expect(localRow.getByRole('button', { name: 'Copy media URL' })).toHaveCount(1);
});

test('row actions sit in the URL row, stay visible, and the title spans the row', async ({
    page,
}) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    const row = await expectReady(page, 0);

    const urlRow = row.locator('.playlist-row-url');
    const skip = urlRow.getByLabel('skip');
    await expect(skip).toBeVisible();
    // No hover reveal: the enabled advance trigger is fully opaque with no pointer over the row.
    // (Skip is disabled with a single item, so its opacity is the disabled style.)
    await expect(urlRow.getByRole('button', { name: 'More advance options' })).toHaveCSS(
        'opacity',
        '1',
    );

    // In line with the media link: same vertical band as the link.
    const linkBox = await urlRow.getByRole('link').boundingBox();
    const skipBox = await skip.boundingBox();
    expect(linkBox).not.toBeNull();
    expect(skipBox).not.toBeNull();
    if (linkBox === null || skipBox === null) {
        return;
    }
    expect(skipBox.y).toBeGreaterThanOrEqual(linkBox.y - 4);
    expect(skipBox.y + skipBox.height).toBeLessThanOrEqual(linkBox.y + linkBox.height + 4);

    // The title is not clipped on the right: it reaches the row's content edge.
    const titleBox = await row.locator('.playlist-row-title').boundingBox();
    const rowBox = await row.boundingBox();
    expect(titleBox).not.toBeNull();
    expect(rowBox).not.toBeNull();
    if (titleBox === null || rowBox === null) {
        return;
    }
    expect(titleBox.x + titleBox.width).toBeGreaterThan(rowBox.x + rowBox.width - 16);
});

test('the row shows the author under the title when the item has one', async ({ page }) => {
    await routeAuthor(page);
    await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    const row = await expectReady(page, 0);
    await expect(row.locator('.playlist-row-author')).toHaveText('Test Channel', {
        timeout: TIMEOUTS.ui,
    });
});

test('a row without an author renders no author line', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    const row = await expectReady(page, 0);
    await expect(row.locator('.playlist-row-author')).toHaveCount(0);
});

test('the advance dropdown re-adds the current item and advances past it', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 1);

    const rows = playlistRows(page);
    await expect(rows.nth(0)).toContainText('cors/short.webm');
    await rows.nth(0).getByRole('button', { name: 'More advance options' }).click();
    await page.getByRole('menuitem', { name: 'Re-add and advance' }).click();

    // The played item leaves the head; the re-added copy waits at the end.
    await expect(rows.nth(0)).toContainText('cors/long.webm', { timeout: TIMEOUTS.ui });
    await expect(rows.nth(0)).toHaveClass(/playlist-row-current/);
    await expect(rows).toHaveCount(2, { timeout: TIMEOUTS.ui });
    await expect(rows.nth(1)).toContainText('cors/short.webm', { timeout: TIMEOUTS.ui });
});

test('the re-add entry is disabled for the current item when there is no next item', async ({
    page,
}) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    const row = await expectReady(page, 0);

    await row.getByRole('button', { name: 'More advance options' }).click();
    await expect(page.getByRole('menuitem', { name: 'Re-add and advance' })).toBeDisabled();
});

test('the re-add entry is disabled for a local file, which has no source URL', async ({ page }) => {
    await page.addInitScript(() => {
        Reflect.deleteProperty(window, 'showOpenFilePicker');
    });
    await createRandomRoom(page);
    const chooser = page.waitForEvent('filechooser');
    await page.getByRole('button', { name: 'Share Local File' }).click();
    await (await chooser).setFiles(CLIP_FILES.short);
    const row = await expectReady(page, 0);

    await row.getByRole('button', { name: 'More advance options' }).click();
    await expect(page.getByRole('menuitem', { name: 'Re-add and advance' })).toBeDisabled();
});

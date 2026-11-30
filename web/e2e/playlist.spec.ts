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
    mediaState,
    playlistRows,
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
    await expectReady(page, 0);

    // The player took the fixture URL as its source.
    const state = await expectMedia(page);
    expect(state?.src).toContain('/cors/short.webm');

    // The second viewer sees the row from the room:snapshot fan-out.
    await expectReady(viewerPage, 0);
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

    await expectReady(page, 0);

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

    await setFixtureStatus(path, 200);
    const retry = page.waitForResponse(
        (response) => response.url().includes('/retry') && response.request().method() === 'POST',
    );
    await failed.getByTestId('playlist-row-retry').click();
    expect((await retry).ok()).toBe(true);

    await expectReady(page, 0);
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
    // eslint-disable-next-line no-restricted-syntax -- server-defined failure reason
    await expect(row).toContainText('MPEG-TS');

    const retry = page.waitForResponse(
        (response) => response.url().includes('/retry') && response.request().method() === 'POST',
    );
    await row.getByTestId('playlist-row-retry').click();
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
    await expect
        .poll(async () => (await mediaState(page))?.src ?? '', { timeout: TIMEOUTS.ui })
        .toContain('/cors/short.webm');

    // Removing the later item leaves the head alone.
    await rows.nth(1).getByTestId('playlist-row-remove').click();
    await expect(rows).toHaveCount(1, { timeout: TIMEOUTS.ui });
    await expect(rows.nth(0)).toHaveClass(/playlist-row-current/);
    await expect
        .poll(async () => (await mediaState(page))?.src ?? '', { timeout: TIMEOUTS.ui })
        .toContain('/cors/short.webm');

    // Skip is pointless with a single item.
    await expect(rows.nth(0).getByTestId('playlist-row-skip')).toBeDisabled();

    await addMedia(page, MEDIA.long);
    await expectReady(page, 1);
    await expect(rows.nth(0).getByTestId('playlist-row-skip')).toBeEnabled();
    await rows.nth(0).getByTestId('playlist-row-skip').click();
    await expect(rows.nth(0)).toHaveClass(/playlist-row-current/);
    await expect
        .poll(async () => (await mediaState(page))?.src ?? '', { timeout: TIMEOUTS.ui })
        .toContain('/cors/long.webm');
});

test('the logs tab records the playlist actions', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 1);
    await playlistRows(page).nth(1).getByTestId('playlist-row-remove').click();
    await expect(playlistRows(page)).toHaveCount(1, { timeout: TIMEOUTS.ui });

    await page.getByTestId('room-sidebar-tab-logs').click();
    const log = page.getByTestId('action-log');
    // eslint-disable-next-line no-restricted-syntax -- the action-log entry is the behaviour under test
    await expect(log).toContainText('Media added', { timeout: TIMEOUTS.ui });
    // eslint-disable-next-line no-restricted-syntax -- the action-log entry is the behaviour under test
    await expect(log).toContainText('Item removed');
});

test('a row and the room header link to the original URL; a local file has no link', async ({
    page,
}) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    const row = await expectReady(page, 0);

    // The row's URL text is a new-tab link to the URL the user added.
    const rowLink = row.getByTestId('playlist-row-link');
    await expect(rowLink).toHaveAttribute('href', MEDIA.short);
    await expect(rowLink).toHaveAttribute('target', '_blank');
    await expect(rowLink).toHaveAttribute('rel', 'noopener noreferrer');
    // The copy button stays next to it.
    await expect(row.getByTestId('playlist-row-copy')).toBeVisible();

    // The header's media name links to the current item's original URL.
    const headerLink = page.locator('.room-header-media-link');
    await expect(headerLink).toHaveAttribute('href', MEDIA.short);
    await expect(headerLink).toHaveAttribute('target', '_blank');

    // A local file has no original, so its row has no link.
    await page.addInitScript(() => {
        Reflect.deleteProperty(window, 'showOpenFilePicker');
    });
    await page.reload();
    await expect(page.getByTestId('playlist-panel')).toBeVisible({ timeout: TIMEOUTS.ui });
    const chooser = page.waitForEvent('filechooser');
    await page.getByTestId('playlist-share-local-file').click();
    await (await chooser).setFiles(CLIP_FILES.short);
    const localRow = await expectReady(page, 1);
    await expect(localRow.getByTestId('playlist-row-link')).toHaveCount(0);
    await expect(localRow.getByTestId('playlist-row-copy')).toHaveCount(1);
});

test('the advance dropdown re-adds the current item and advances past it', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 1);

    const rows = playlistRows(page);
    await expect
        .poll(async () => (await mediaState(page))?.src ?? '', { timeout: TIMEOUTS.ui })
        .toContain('/cors/short.webm');
    await rows.nth(0).getByTestId('playlist-row-advance-menu').click();
    await page.getByTestId('playlist-row-readd').click();

    // The played item leaves the head: the next clip plays, and the re-added
    // copy waits at the end of the queue.
    await expect
        .poll(async () => (await mediaState(page))?.src ?? '', { timeout: TIMEOUTS.ui })
        .toContain('/cors/long.webm');
    await expect(rows.nth(0)).toHaveClass(/playlist-row-current/);
    await expect(rows).toHaveCount(2, { timeout: TIMEOUTS.ui });
});

test('the re-add entry is disabled for the current item when there is no next item', async ({
    page,
}) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    const row = await expectReady(page, 0);

    await row.getByTestId('playlist-row-advance-menu').click();
    await expect(page.getByTestId('playlist-row-readd')).toBeDisabled();
});

test('the re-add entry is disabled for a local file, which has no source URL', async ({ page }) => {
    await page.addInitScript(() => {
        Reflect.deleteProperty(window, 'showOpenFilePicker');
    });
    await createRandomRoom(page);
    const chooser = page.waitForEvent('filechooser');
    await page.getByTestId('playlist-share-local-file').click();
    await (await chooser).setFiles(CLIP_FILES.short);
    const row = await expectReady(page, 0);

    await row.getByTestId('playlist-row-advance-menu').click();
    await expect(page.getByTestId('playlist-row-readd')).toBeDisabled();
});

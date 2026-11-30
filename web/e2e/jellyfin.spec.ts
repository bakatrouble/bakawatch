import { type Locator, type Page, expect, test } from '@playwright/test';

import { JELLYFIN, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectMedia,
    expectPlaying,
    mediaState,
    playlistRows,
    togglePlayback,
} from './support/helpers';

// Fake Jellyfin ids (see the fixture server's /jellyfin routes).
const SERIES = '00000000000000000000000000000100';
const SEASON_1 = '00000000000000000000000000000200';

function itemPage(id: string): string {
    return `${JELLYFIN.base}/web/#/details?id=${id}`;
}

// The import preview lives in a modal; its footer buttons sit outside the section.
function importDialog(page: Page) {
    return page.getByTestId('playlist-import-dialog');
}

async function addSeasonExpectPreview(page: Page, id: string): Promise<Locator> {
    const responsePromise = page.waitForResponse(
        (response) =>
            response.url().includes('/playlist/items') && response.request().method() === 'POST',
    );
    await addMedia(page, itemPage(id));
    const response = await responsePromise;
    // A season is not one item: the add answers with the preview problem.
    expect(response.status()).toBe(409);
    const problem = (await response.json()) as { type: string };
    expect(problem.type).toBe('bakawatch:problem:playlist_preview_required');

    const preview = page.getByTestId('playlist-import-preview');
    await expect(preview).toBeVisible({ timeout: TIMEOUTS.ui });
    return preview;
}

async function expectProxyThumbnails(preview: Locator): Promise<void> {
    // Thumbnails are proxy URLs, never the keyed Jellyfin image URL.
    const thumbs = await preview
        .locator('img')
        .evaluateAll((images) => images.map((image) => image.getAttribute('src') ?? ''));
    expect(thumbs).toHaveLength(2);
    for (const src of thumbs) {
        expect(src.startsWith('/api/media/proxy/')).toBe(true);
    }
}

async function submitImport(page: Page): Promise<void> {
    const importButton = page.getByTestId('playlist-import-submit');
    await expect(importButton).toBeEnabled();
    await importButton.click();
    await expect(playlistRows(page)).toHaveCount(2, { timeout: TIMEOUTS.ui });
}

// Adds the season through the preview modal, imports it, then dismisses the
// modal (it stays open after the import) to reach the room.
async function openImportedSeason(page: Page): Promise<void> {
    await createRandomRoom(page);
    await addMedia(page, itemPage(SEASON_1));
    await expect(page.getByTestId('playlist-import-preview')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await importDialog(page).getByTestId('playlist-import-submit').click();
    await expect(playlistRows(page)).toHaveCount(2, { timeout: TIMEOUTS.ui });
    await importDialog(page).getByTestId('playlist-import-cancel').click();
    await expect(page.getByTestId('playlist-import-preview')).toHaveCount(0);
}

function trackRequests(page: Page) {
    // Everything the browser asks for, to prove the relay keeps the key.
    const proxied: string[] = [];
    const upstream: string[] = [];
    page.on('request', (request) => {
        const url = new URL(request.url());
        if (url.pathname.startsWith('/api/media/proxy/')) {
            proxied.push(url.pathname);
        }
        if (`${url.protocol}//${url.host}` === new URL(JELLYFIN.base).origin) {
            upstream.push(request.url());
        }
    });
    return { proxied, upstream };
}

async function expectHeadResolved(page: Page): Promise<void> {
    // The imported head plays next, so the import resolves it: the row leaves
    // `resolving` and the stage mounts without a skip.
    await expect(playlistRows(page).first().locator('.playlist-row-status')).toHaveCount(0, {
        timeout: TIMEOUTS.resolve,
    });
    const media = await expectMedia(page);
    expect(media).not.toBeNull();
}

async function expectBothRowsResolved(page: Page): Promise<void> {
    // The head resolves on import (it plays next); never skip onto the second
    // row, so the only way it can resolve is the paced background queue the
    // import now also feeds.
    await expect(playlistRows(page).first().locator('.playlist-row-status')).toHaveCount(0, {
        timeout: TIMEOUTS.resolve,
    });
    await expect(playlistRows(page).nth(1).locator('.playlist-row-status')).toHaveCount(0, {
        timeout: TIMEOUTS.resolve,
    });
}

async function skipToSecond(page: Page): Promise<void> {
    // Skipping onto the second imported entry resolves it on the way, and the
    // room resumes playing.
    await playlistRows(page).first().getByTestId('playlist-row-skip').click();
    await expect(playlistRows(page)).toHaveCount(1, { timeout: TIMEOUTS.ui });
    await expect(playlistRows(page).first().locator('.playlist-row-status')).toHaveCount(0, {
        timeout: TIMEOUTS.resolve,
    });
    await expectMedia(page);
    await expectPlaying(page);
    expect((await mediaState(page))?.paused).toBe(false);
}

test('a season link opens the import preview and imports its playable episodes', async ({
    page,
}) => {
    await createRandomRoom(page);
    const preview = await addSeasonExpectPreview(page, SEASON_1);
    await expectProxyThumbnails(preview);
    await submitImport(page);

    // The key never reaches the page.
    expect(await page.content()).not.toContain(JELLYFIN.key);
});

test('a series link opens the import preview, and cancel adds nothing', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, itemPage(SERIES));

    const preview = page.getByTestId('playlist-import-preview');
    await expect(preview).toBeVisible({ timeout: TIMEOUTS.ui });

    // Cancel drops the preview and adds nothing.
    await importDialog(page).getByTestId('playlist-import-cancel').click();
    await expect(page.getByTestId('playlist-import-preview')).toHaveCount(0);
    await expect(playlistRows(page)).toHaveCount(0);
});

test('an imported season resolves its first episode and plays it through the proxy', async ({
    page,
}) => {
    const { proxied, upstream } = trackRequests(page);
    await openImportedSeason(page);
    await expectHeadResolved(page);

    await togglePlayback(page);
    await expectPlaying(page);
    expect((await mediaState(page))?.paused).toBe(false);

    expect(proxied.length).toBeGreaterThan(0);
    // The key never reaches the browser, and the server keyed the upstream.
    expect(upstream).toEqual([]);
    expect(await page.content()).not.toContain(JELLYFIN.key);

    await skipToSecond(page);
});

test('an imported entry behind the head resolves in the background, without being played', async ({
    page,
}) => {
    await openImportedSeason(page);
    await expectBothRowsResolved(page);
});

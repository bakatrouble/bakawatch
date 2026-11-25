import { expect, type Page, test } from '@playwright/test';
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
    return page.getByRole('dialog', { name: 'Import playlist' });
}

test('a season link opens the import preview and imports its playable episodes', async ({
    page,
}) => {
    await createRandomRoom(page);
    const responsePromise = page.waitForResponse(
        (response) =>
            response.url().includes('/playlist/items') && response.request().method() === 'POST',
    );
    await addMedia(page, itemPage(SEASON_1));
    const response = await responsePromise;
    // A season is not one item: the add answers with the preview problem.
    expect(response.status()).toBe(409);
    const problem = (await response.json()) as { type: string };
    expect(problem.type).toBe('bakawatch:problem:playlist_preview_required');

    const preview = page.getByLabel('playlist import');
    await expect(preview).toBeVisible({ timeout: TIMEOUTS.ui });
    await expect(preview).toContainText('S01E01 – Pilot');
    await expect(preview).toContainText('S01E02 – Second');
    // The virtual episode stays listed, unavailable, and is not selected.
    await expect(preview).toContainText('missing episode');
    await expect(preview).not.toContainText('Special');

    // Thumbnails are proxy URLs, never the keyed Jellyfin image URL.
    const thumbs = await preview
        .locator('img')
        .evaluateAll((images) => images.map((image) => image.getAttribute('src') ?? ''));
    expect(thumbs).toHaveLength(2);
    for (const src of thumbs) {
        expect(src.startsWith('/api/media/proxy/')).toBe(true);
    }

    const importButton = page.getByRole('button', { name: 'Import (2)' });
    await expect(importButton).toBeEnabled();
    await importButton.click();
    await expect(preview).toContainText('Added 2', { timeout: TIMEOUTS.ui });
    await expect(playlistRows(page)).toHaveCount(2, { timeout: TIMEOUTS.ui });

    // The key never reaches the page.
    expect(await page.content()).not.toContain(JELLYFIN.key);
});

test('a series preview lists every season in order, specials last', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, itemPage(SERIES));

    const preview = page.getByLabel('playlist import');
    await expect(preview).toBeVisible({ timeout: TIMEOUTS.ui });
    const names = await preview
        .getByRole('checkbox')
        .evaluateAll((boxes) => boxes.map((box) => box.getAttribute('aria-label') ?? ''));
    expect(names).toEqual([
        'S01E01 – Pilot',
        'S01E02 – Second',
        'S01E03 – Missing',
        'S02E01 – Return',
        'S00E01 – Special',
    ]);

    // Cancel drops the preview and adds nothing.
    await importDialog(page).getByRole('button', { name: 'Cancel' }).click();
    await expect(page.getByLabel('playlist import')).toHaveCount(0);
    await expect(playlistRows(page)).toHaveCount(0);
});

test('an imported season resolves its first episode and plays it through the proxy', async ({
    page,
}) => {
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

    await createRandomRoom(page);
    await addMedia(page, itemPage(SEASON_1));
    const preview = page.getByLabel('playlist import');
    await expect(preview).toBeVisible({ timeout: TIMEOUTS.ui });
    await importDialog(page).getByRole('button', { name: 'Import (2)' }).click();
    await expect(playlistRows(page)).toHaveCount(2, { timeout: TIMEOUTS.ui });
    // The modal stays open after the import; dismiss it to reach the room.
    await importDialog(page).getByRole('button', { name: 'Cancel' }).click();
    await expect(page.getByLabel('playlist import')).toHaveCount(0);

    // The imported head plays next, so the import resolves it: the row leaves
    // `resolving` and the stage mounts without a skip.
    const head = playlistRows(page).first();
    await expect(head.locator('.playlist-row-status')).toHaveCount(0, {
        timeout: TIMEOUTS.resolve,
    });
    const media = await expectMedia(page);
    expect(media).not.toBeNull();

    await togglePlayback(page);
    await expectPlaying(page);
    expect((await mediaState(page))?.paused).toBe(false);

    expect(proxied.length).toBeGreaterThan(0);
    // The key never reaches the browser, and the server keyed the upstream.
    expect(upstream).toEqual([]);
    expect(await page.content()).not.toContain(JELLYFIN.key);

    // Skipping onto the second imported entry resolves it on the way, and
    // the room resumes playing.
    await playlistRows(page).first().getByLabel('skip').click();
    await expect(playlistRows(page)).toHaveCount(1, { timeout: TIMEOUTS.ui });
    await expect(playlistRows(page).first().locator('.playlist-row-status')).toHaveCount(0, {
        timeout: TIMEOUTS.resolve,
    });
    await expectMedia(page);
    await expectPlaying(page);
    expect((await mediaState(page))?.paused).toBe(false);
});

test('an imported entry behind the head resolves in the background, without being played', async ({
    page,
}) => {
    await createRandomRoom(page);
    await addMedia(page, itemPage(SEASON_1));
    const preview = page.getByLabel('playlist import');
    await expect(preview).toBeVisible({ timeout: TIMEOUTS.ui });
    await importDialog(page).getByRole('button', { name: 'Import (2)' }).click();
    await expect(playlistRows(page)).toHaveCount(2, { timeout: TIMEOUTS.ui });
    await importDialog(page).getByRole('button', { name: 'Cancel' }).click();
    await expect(page.getByLabel('playlist import')).toHaveCount(0);

    // The head resolves on import (it plays next); never skip onto the
    // second row, so the only way it can resolve is the paced background
    // queue (SYNC-281) the import now also feeds.
    await expect(playlistRows(page).first().locator('.playlist-row-status')).toHaveCount(0, {
        timeout: TIMEOUTS.resolve,
    });
    await expect(playlistRows(page).nth(1).locator('.playlist-row-status')).toHaveCount(0, {
        timeout: TIMEOUTS.resolve,
    });
});

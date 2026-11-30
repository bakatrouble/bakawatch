// The viewer list is the sheet's Watchers tab; the side panel keeps it below the tabs.
import { expect, type Page, test } from '@playwright/test';
import { TIMEOUTS } from './support/config';
import { enterRandomRoom, preferMobileLayout } from './support/helpers';

/** The sheet is open: its tab, sheet class and inert state all say so. */
async function expectSheetOpen(page: Page): Promise<void> {
    const sheet = page.locator('.room-sidebar');
    await expect(sheet).not.toHaveClass(/room-sidebar-collapsed/, { timeout: TIMEOUTS.ui });
    await expect(sheet).toBeVisible();
    await expect(sheet).not.toHaveAttribute('inert', '');
}

test.describe('sheet watchers tab', () => {
    test.use({ viewport: { width: 390, height: 844 } });

    test.beforeEach(async ({ page }) => {
        await preferMobileLayout(page.context(), 'sheet');
    });

    test('the viewer list is its own Watchers tab in the sheet', async ({ page }) => {
        await enterRandomRoom(page);
        await page.getByTestId('room-panel-toggle').click();
        await expectSheetOpen(page);

        const viewers = page.getByTestId('room-viewers');
        const watchers = page.getByTestId('room-sidebar-tab-watchers');
        const playlist = page.getByTestId('room-sidebar-tab-playlist');
        await expect(watchers).toHaveAttribute('aria-pressed', 'false');
        // Playlist first: the viewer list is not rendered under the playlist.
        await expect(playlist).toHaveAttribute('aria-pressed', 'true');
        await expect(viewers).toHaveCount(0);

        await watchers.click();
        await expect(watchers).toHaveAttribute('aria-pressed', 'true');
        await expect(viewers).toBeVisible();
        await expect(page.locator('.room-sidebar-head [role="tablist"]')).toBeVisible();

        await playlist.click();
        await expect(viewers).toHaveCount(0);
    });

    test('widening to desktop falls back from Watchers to Playlist', async ({ page }) => {
        await enterRandomRoom(page);
        await page.getByTestId('room-panel-toggle').click();
        await expectSheetOpen(page);
        await page.getByTestId('room-sidebar-tab-watchers').click();
        await expect(page.getByTestId('room-viewers')).toBeVisible();

        await page.setViewportSize({ width: 1280, height: 800 });
        await expect(page.getByTestId('room-sidebar-tab-watchers')).toHaveCount(0);
        await expect(page.getByTestId('room-sidebar-tab-playlist')).toHaveAttribute(
            'aria-pressed',
            'true',
        );
        // The side panel keeps the viewer list visible below the playlist.
        await expect(page.getByTestId('room-viewers')).toBeVisible();
    });
});

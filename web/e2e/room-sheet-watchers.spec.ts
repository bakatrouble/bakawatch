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
        await page.getByRole('button', { name: 'Show panel' }).click();
        await expectSheetOpen(page);

        const viewers = page.getByRole('region', { name: 'Viewers' });
        const watchers = page.getByRole('button', { name: 'Watchers', exact: true });
        const playlist = page.getByRole('button', { name: 'Playlist', exact: true });
        await expect(watchers).toHaveAttribute('aria-pressed', 'false');
        // Playlist first: the viewer list is not rendered under the playlist.
        await expect(playlist).toHaveAttribute('aria-pressed', 'true');
        await expect(viewers).toHaveCount(0);

        await watchers.click();
        await expect(watchers).toHaveAttribute('aria-pressed', 'true');
        await expect(viewers).toBeVisible();
        await expect(page.locator('.room-sidebar-head fieldset')).toBeVisible();

        await playlist.click();
        await expect(viewers).toHaveCount(0);
    });

    test('the tab row fits beside the sheet actions on a phone', async ({ page }) => {
        await enterRandomRoom(page);
        await page.getByRole('button', { name: 'Show panel' }).click();
        await expectSheetOpen(page);
        const fit = await page.evaluate(() => {
            const head = document.querySelector('.room-sidebar-head');
            const tabs = document.querySelector('.room-sidebar-tabs');
            const actions = head?.children[1];
            if (head === null || tabs === null || actions === undefined) {
                throw new Error('missing sidebar head');
            }
            return {
                tabsRight: tabs.getBoundingClientRect().right,
                actionsLeft: actions.getBoundingClientRect().left,
                headRight: head.getBoundingClientRect().right,
                headScroll: head.scrollWidth - head.clientWidth,
            };
        });
        expect(fit.tabsRight).toBeLessThanOrEqual(fit.actionsLeft);
        expect(fit.headScroll).toBeLessThanOrEqual(0);
    });

    test('widening to desktop falls back from Watchers to Playlist', async ({ page }) => {
        await enterRandomRoom(page);
        await page.getByRole('button', { name: 'Show panel' }).click();
        await expectSheetOpen(page);
        await page.getByRole('button', { name: 'Watchers', exact: true }).click();
        await expect(page.getByRole('region', { name: 'Viewers' })).toBeVisible();

        await page.setViewportSize({ width: 1280, height: 800 });
        await expect(page.getByRole('button', { name: 'Watchers', exact: true })).toHaveCount(0);
        await expect(page.getByRole('button', { name: 'Playlist', exact: true })).toHaveAttribute(
            'aria-pressed',
            'true',
        );
        // The side panel keeps the viewer list visible below the playlist.
        await expect(page.getByRole('region', { name: 'Viewers' })).toBeVisible();
    });
});

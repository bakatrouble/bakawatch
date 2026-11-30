// Mobile room layout, bottom-sheet mode (the default): the sidebar opens as a
// sheet and the video keeps playing under it. Opened and closed by the header
// toggle, the X, a handle drag (pointer events) and a content swipe (touch
// events). Phone viewport 390x844. Footer pill and drag cases live in
// room-sheet-edges.spec.ts.
import { type Page, expect, test } from '@playwright/test';

import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    enterRandomRoom,
    expectMedia,
    expectReady,
    mediaState,
    preferMobileLayout,
    togglePlayback,
} from './support/helpers';
import {
    centre,
    dragDown,
    settledTitleSpot,
    expectSheetClosed,
    expectSheetOpen,
    touchSwipeDown,
} from './support/room-sheet';

test.use({ viewport: { height: 844, width: 390 } });

/** Playback started and the current time keeps advancing. */
async function expectPlaying(page: Page): Promise<void> {
    await expect
        .poll(async () => (await mediaState(page))?.paused ?? true, { timeout: TIMEOUTS.playback })
        .toBe(false);
    const before = (await mediaState(page))?.currentTime ?? 0;
    await expect
        .poll(async () => (await mediaState(page))?.currentTime ?? 0, {
            timeout: TIMEOUTS.playback,
        })
        .toBeGreaterThan(before + 0.3);
}

/** The embeds icon opens its popover; Escape closes it without moving the sheet. */
async function expectEmbedsPopover(page: Page): Promise<void> {
    await page.getByTestId('sidebar-embeds').click();
    await expect(page.getByTestId('embeds-popover-heading')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('embeds-popover-heading')).toBeHidden({
        timeout: TIMEOUTS.ui,
    });
}

/** The settings icon opens the dialog; Done closes it. */
async function expectSettingsDialog(page: Page): Promise<void> {
    await page.getByTestId('room-sidebar-settings-button').click();
    const settings = page.getByTestId('room-settings-dialog');
    await expect(settings).toBeVisible({ timeout: TIMEOUTS.ui });
    await settings.getByTestId('room-settings-done').click();
    await expect(settings).toBeHidden({ timeout: TIMEOUTS.ui });
}

test.describe('bottom sheet', () => {
    test.beforeEach(async ({ page }) => {
        await preferMobileLayout(page.context(), 'sheet');
    });

    test('the sheet opens under the video, and the video keeps playing', async ({ page }) => {
        await enterRandomRoom(page);
        // Closed by default.
        await expectSheetClosed(page);

        await page.getByTestId('room-panel-toggle').click();
        await expectSheetOpen(page);
        await addMedia(page, MEDIA.long);
        await expectReady(page, 0);
        await expectMedia(page);

        // The video keeps playing under the open sheet.
        await togglePlayback(page);
        await expectPlaying(page);
    });

    test('the X closes the sheet and focus returns to the toggle', async ({ page }) => {
        await enterRandomRoom(page);
        await page.getByTestId('room-panel-toggle').click();
        await expectSheetOpen(page);

        await page.getByTestId('room-sheet-close').click();
        await expectSheetClosed(page);
        await expect(page.getByTestId('room-panel-toggle')).toBeFocused();
    });

    test('the header toggle opens and closes the sheet', async ({ page }) => {
        await enterRandomRoom(page);
        await page.getByTestId('room-panel-toggle').click();
        await expectSheetOpen(page);
        await page.getByTestId('room-panel-toggle').click();
        await expectSheetClosed(page);
        await page.getByTestId('room-panel-toggle').click();
        await expectSheetOpen(page);
    });

    test('dragging the handle down past the threshold closes the sheet', async ({ page }) => {
        await enterRandomRoom(page);
        await page.getByTestId('room-panel-toggle').click();
        await expectSheetOpen(page);

        const handle = page.locator('.room-sheet-handle');
        await dragDown(page, await centre(handle), 360);
        await expectSheetClosed(page);
        await expect(page.getByTestId('room-panel-toggle')).toBeFocused();
    });

    test('a short drag snaps the sheet back open', async ({ page }) => {
        await enterRandomRoom(page);
        await page.getByTestId('room-panel-toggle').click();
        await expectSheetOpen(page);

        await dragDown(page, await centre(page.locator('.room-sheet-handle')), 30);
        await expectSheetOpen(page);
    });

    test('dragging the title row closes the sheet too', async ({ page }) => {
        await enterRandomRoom(page);
        await page.getByTestId('room-panel-toggle').click();
        await expectSheetOpen(page);

        await dragDown(page, await settledTitleSpot(page), 360);
        await expectSheetClosed(page);
    });

    test('the sidebar icons in the title row are clickable; the row still drags the sheet', async ({
        page,
    }) => {
        await enterRandomRoom(page);
        await page.getByTestId('room-panel-toggle').click();
        await expectSheetOpen(page);

        await expectEmbedsPopover(page);
        await expectSettingsDialog(page);
        await expectSheetOpen(page);

        await dragDown(page, await settledTitleSpot(page), 360);
        await expectSheetClosed(page);
    });

    test('a downward swipe on the content closes the sheet', async ({ page }) => {
        await enterRandomRoom(page);
        await page.getByTestId('room-panel-toggle').click();
        await expectSheetOpen(page);

        const body = page.locator('.room-sidebar-inner');
        await touchSwipeDown(body, 360);
        await expectSheetClosed(page);

        await page.getByTestId('room-panel-toggle').click();
        await expectSheetOpen(page);
    });

    test('the sidebar is inert in landscape on a phone', async ({ page }) => {
        await page.setViewportSize({ height: 390, width: 844 });
        await enterRandomRoom(page);
        await expect(page.locator('.room-sidebar')).toHaveAttribute('inert', '');
    });
});

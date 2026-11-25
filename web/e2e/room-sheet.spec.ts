// Mobile room layout, bottom-sheet mode (the default): the video stays pinned
// at the top and the sidebar opens as a sheet under it. Opened and closed by
// the header toggle, the X, a handle drag (pointer events) and a content swipe
// (touch events). Phone viewport 390x844. Footer edges and reduced-motion
// cases live in room-sheet-edges.spec.ts and room-sheet-reduced-motion.spec.ts.
import { expect, test } from '@playwright/test';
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
    emptyTitleSpot,
    expectSheetClosed,
    expectSheetOpen,
    geometry,
    touchSwipeDown,
} from './support/room-sheet';

test.use({ viewport: { width: 390, height: 844 } });

test.describe('bottom sheet', () => {
    test.beforeEach(async ({ page }) => {
        await preferMobileLayout(page.context(), 'sheet');
    });

    test('the sheet opens under the video, which stays on top and keeps playing', async ({
        page,
    }) => {
        await enterRandomRoom(page);
        await expect(page.locator('.room-layout')).toHaveClass(/room-layout-sheet/);
        // Closed by default: the video takes the whole area.
        await expectSheetClosed(page);

        await page.getByRole('button', { name: 'Show panel' }).click();
        await expectSheetOpen(page);
        await addMedia(page, MEDIA.long);
        await expectReady(page, 0);
        await expectMedia(page);

        const shown = await geometry(page);
        // The video is pinned to the top of the layout at 16:9, full width.
        expect(Math.abs(shown.stageTop - shown.layoutTop)).toBeLessThan(1);
        expect(Math.abs(shown.stageLeft - shown.layoutLeft)).toBeLessThan(1);
        expect(Math.abs(shown.stageHeight / shown.stageWidth - 9 / 16)).toBeLessThan(0.02);
        // The sheet starts 0.5rem under the video and runs down to the layout's bottom.
        expect(Math.abs(shown.sheetTop - shown.stageBottom - 8)).toBeLessThan(1);
        expect(Math.abs(shown.sheetBottom - shown.layoutBottom)).toBeLessThan(1);
        expect(shown.sheetHeight).toBeGreaterThan(300);
        expect(shown.sheetTranslateY).toBeCloseTo(0, 0);

        // The video keeps playing under the open sheet.
        await togglePlayback(page);
        await expect
            .poll(async () => (await mediaState(page))?.paused ?? true, {
                timeout: TIMEOUTS.playback,
            })
            .toBe(false);
        const before = (await mediaState(page))?.currentTime ?? 0;
        await expect
            .poll(async () => (await mediaState(page))?.currentTime ?? 0, {
                timeout: TIMEOUTS.playback,
            })
            .toBeGreaterThan(before + 0.3);
    });

    test('the X closes the sheet, the video takes the area, and focus returns to the toggle', async ({
        page,
    }) => {
        await enterRandomRoom(page);
        await page.getByRole('button', { name: 'Show panel' }).click();
        await expectSheetOpen(page);
        const openStageHeight = (await geometry(page)).stageHeight;

        await page.getByRole('button', { name: 'Close panel' }).click();
        await expectSheetClosed(page);
        await expect(page.getByRole('button', { name: 'Show panel' })).toBeFocused();
        await expect
            .poll(async () => (await geometry(page)).stageHeight, { timeout: TIMEOUTS.ui })
            .toBeGreaterThan(openStageHeight + 200);
        expect((await geometry(page)).stageWidth).toBeGreaterThan(340);
    });

    test('the header toggle opens and closes the sheet', async ({ page }) => {
        await enterRandomRoom(page);
        await page.getByRole('button', { name: 'Show panel' }).click();
        await expectSheetOpen(page);
        await page.getByRole('button', { name: 'Hide panel' }).click();
        await expectSheetClosed(page);
        await page.getByRole('button', { name: 'Show panel' }).click();
        await expectSheetOpen(page);
    });

    test('dragging the handle down past the threshold closes the sheet', async ({ page }) => {
        await enterRandomRoom(page);
        await page.getByRole('button', { name: 'Show panel' }).click();
        await expectSheetOpen(page);

        const handle = page.locator('.room-sheet-handle');
        await dragDown(page, await centre(handle), 360);
        await expectSheetClosed(page);
        await expect(page.getByRole('button', { name: 'Show panel' })).toBeFocused();
    });

    test('a short drag snaps the sheet back open', async ({ page }) => {
        await enterRandomRoom(page);
        await page.getByRole('button', { name: 'Show panel' }).click();
        await expectSheetOpen(page);

        await dragDown(page, await centre(page.locator('.room-sheet-handle')), 30);
        await expectSheetOpen(page);
        // Back at rest: no drag offset, and the sheet sits under the video.
        await expect
            .poll(async () => (await geometry(page)).sheetTranslateY, { timeout: TIMEOUTS.ui })
            .toBeCloseTo(0, 0);
        const rest = await geometry(page);
        expect(Math.abs(rest.sheetTop - rest.stageBottom - 8)).toBeLessThan(1);
    });

    test('dragging the title row closes the sheet too', async ({ page }) => {
        await enterRandomRoom(page);
        await page.getByRole('button', { name: 'Show panel' }).click();
        await expectSheetOpen(page);

        await dragDown(page, await emptyTitleSpot(page), 360);
        await expectSheetClosed(page);
    });

    test('the sidebar icons in the title row are clickable; the row still drags the sheet', async ({
        page,
    }) => {
        await enterRandomRoom(page);
        await page.getByRole('button', { name: 'Show panel' }).click();
        await expectSheetOpen(page);

        const embeds = page.getByRole('button', { name: 'Embeds', exact: true });
        await embeds.click();
        await expect(page.getByText('Open in new window')).toBeVisible({ timeout: TIMEOUTS.ui });
        await page.keyboard.press('Escape');
        await expect(page.getByText('Open in new window')).toBeHidden({ timeout: TIMEOUTS.ui });

        await page.getByRole('button', { name: 'Room settings', exact: true }).click();
        const settings = page.getByRole('dialog', { name: 'Room settings' });
        await expect(settings).toBeVisible({ timeout: TIMEOUTS.ui });
        await settings.getByRole('button', { name: 'Done' }).click();
        await expect(settings).toBeHidden({ timeout: TIMEOUTS.ui });
        await expectSheetOpen(page);

        await dragDown(page, await emptyTitleSpot(page), 360);
        await expectSheetClosed(page);
    });

    test('a downward swipe on the content closes the sheet', async ({ page }) => {
        await enterRandomRoom(page);
        await page.getByRole('button', { name: 'Show panel' }).click();
        await expectSheetOpen(page);

        const body = page.locator('.room-sidebar-inner');
        await touchSwipeDown(body, 360);
        await expectSheetClosed(page);

        await page.getByRole('button', { name: 'Show panel' }).click();
        await expectSheetOpen(page);
    });

    test('the sheet is not used in landscape on a phone', async ({ page }) => {
        await page.setViewportSize({ width: 844, height: 390 });
        await enterRandomRoom(page);
        await expect(page.locator('.room-layout')).not.toHaveClass(/room-layout-sheet/);
        await expect(page.locator('.room-sidebar')).toHaveAttribute('inert', '');
    });
});

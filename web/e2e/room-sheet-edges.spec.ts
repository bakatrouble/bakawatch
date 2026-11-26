// The sheet's footer pill and edge geometry: the pill opens the closed sheet,
// stays under the open sheet, and the video follows the sheet's edge while a
// drag is in progress. Geometry helpers live in support/room-sheet.ts.
import { expect, test } from '@playwright/test';
import { TIMEOUTS } from './support/config';
import { enterRandomRoom, preferMobileLayout } from './support/helpers';
import { centre, expectSheetClosed, expectSheetOpen, geometry } from './support/room-sheet';

test.use({ viewport: { width: 390, height: 844 } });

test.describe('bottom sheet footer and edges', () => {
    test.beforeEach(async ({ page }) => {
        await preferMobileLayout(page.context(), 'sheet');
    });

    test('the footer pill opens the closed sheet; the open sheet covers the footer', async ({
        page,
    }) => {
        await enterRandomRoom(page);
        const pill = page.getByRole('button', { name: /^Playlist ·/ });
        await expect(pill).toBeVisible({ timeout: TIMEOUTS.ui });
        await pill.click();
        await expectSheetOpen(page);
        await expect(pill).toBeHidden({ timeout: TIMEOUTS.ui });

        // The footer's legal line sits under the open sheet.
        const underSheet = await page.evaluate(() => {
            const legal = document.querySelector('.room-footer p');
            if (legal === null) {
                throw new Error('missing footer');
            }
            const box = legal.getBoundingClientRect();
            const hit = document.elementFromPoint(box.left + 4, box.top + box.height / 2);
            return hit?.closest('.room-sidebar') !== null && hit !== null;
        });
        expect(underSheet).toBe(true);

        // The sheet runs to the bottom of the screen.
        const geo = await geometry(page);
        expect(Math.abs(geo.sheetBottom - geo.viewport)).toBeLessThan(1);

        // Closing shows the pill again.
        await page.getByRole('button', { name: 'Hide panel' }).click();
        await expectSheetClosed(page);
        await expect(page.getByRole('button', { name: /^Playlist ·/ })).toBeVisible({
            timeout: TIMEOUTS.ui,
        });
    });

    test('the video and the sheet keep a 0.5rem gap, and the video follows the sheet edge while dragged', async ({
        page,
    }) => {
        await enterRandomRoom(page);
        await page.getByRole('button', { name: 'Show panel' }).click();
        await expectSheetOpen(page);
        await expect
            .poll(
                async () =>
                    Math.abs(
                        (await geometry(page)).sheetTop - (await geometry(page)).stageBottom - 8,
                    ),
                {
                    timeout: TIMEOUTS.ui,
                },
            )
            .toBeLessThan(1);

        // Hold the handle and move: read both edges at two drag positions.
        const from = await centre(page.locator('.room-sheet-handle'));
        await page.mouse.move(from.x, from.y);
        await page.mouse.down();
        await page.mouse.move(from.x, from.y + 60, { steps: 6 });
        const first = await geometry(page);
        await page.mouse.move(from.x, from.y + 120, { steps: 6 });
        const second = await geometry(page);
        await page.mouse.up();

        expect(first.sheetTop).toBeGreaterThan(first.stageBottom);
        expect(Math.abs(first.sheetTop - first.stageBottom - 8)).toBeLessThan(1);
        expect(Math.abs(second.sheetTop - second.stageBottom - 8)).toBeLessThan(1);
        // The video grew with the sheet's move.
        expect(second.stageBottom - first.stageBottom).toBeGreaterThan(50);
        expect(
            Math.abs(second.stageBottom - first.stageBottom - (second.sheetTop - first.sheetTop)),
        ).toBeLessThan(2);
        // A short drag snaps back: the sheet is open again at rest.
        await expect
            .poll(
                async () =>
                    Math.abs(
                        (await geometry(page)).sheetTop - (await geometry(page)).stageBottom - 8,
                    ),
                {
                    timeout: TIMEOUTS.ui,
                },
            )
            .toBeLessThan(1);
    });

    test('dragging the pill up opens the sheet and it follows the finger', async ({ page }) => {
        await enterRandomRoom(page);
        const pill = page.getByRole('button', { name: /^Playlist ·/ });
        await expect(pill).toBeVisible({ timeout: TIMEOUTS.ui });
        // The pill slides in from below on its first show. A hover waits until
        // the box is stable and receives the pointer, so the centre read next is
        // the pill's resting position, not a point mid-animation.
        await pill.hover();
        const from = await centre(pill);
        await page.mouse.down();
        await page.mouse.move(from.x, from.y - 120, { steps: 8 });
        const mid = await geometry(page);
        await page.mouse.move(from.x, from.y - 320, { steps: 8 });
        await page.mouse.up();
        // The sheet rose with the finger and then settled open.
        await expectSheetOpen(page);
        const open = await geometry(page);
        expect(mid.sheetTop).toBeGreaterThan(open.sheetTop);
        expect(Math.abs(open.sheetBottom - open.viewport)).toBeLessThan(1);
        await expect(pill).toBeHidden({ timeout: TIMEOUTS.ui });
    });

    test('the pill has a transition', async ({ page }) => {
        await enterRandomRoom(page);
        const pill = page.getByRole('button', { name: /^Playlist ·/ });
        await expect(pill).toBeVisible({ timeout: TIMEOUTS.ui });
        const duration = await pill.evaluate((el) => getComputedStyle(el).transitionDuration);
        expect(duration).toContain('0.2s');
        const property = await pill.evaluate((el) => getComputedStyle(el).transitionProperty);
        expect(property).toContain('opacity');
    });
});

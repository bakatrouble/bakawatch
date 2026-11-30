// The sheet's footer pill and drags: the pill opens the closed sheet and comes
// back when the sheet is hidden, a pill drag opens the sheet, and a short
// handle drag leaves it open.
import { type Page, expect, test } from '@playwright/test';

import { TIMEOUTS } from './support/config';
import { enterRandomRoom, preferMobileLayout } from './support/helpers';
import { centre, expectSheetClosed, expectSheetOpen } from './support/room-sheet';

test.use({ viewport: { height: 844, width: 390 } });

// Drag the pill upwards in two moves, the way a finger would.
async function dragPillUp(page: Page, from: { x: number; y: number }): Promise<void> {
    await page.mouse.down();
    await page.mouse.move(from.x, from.y - 120, { steps: 8 });
    await page.mouse.move(from.x, from.y - 320, { steps: 8 });
    await page.mouse.up();
}

test.describe('bottom sheet footer and edges', () => {
    test.beforeEach(async ({ page }) => {
        await preferMobileLayout(page.context(), 'sheet');
    });

    test('the footer pill opens the closed sheet and returns when the sheet is hidden', async ({
        page,
    }) => {
        await enterRandomRoom(page);
        const pill = page.getByTestId('room-sheet-pill');
        await expect(pill).toBeVisible({ timeout: TIMEOUTS.ui });
        await pill.click();
        await expectSheetOpen(page);
        await expect(pill).toBeHidden({ timeout: TIMEOUTS.ui });

        await page.getByTestId('room-panel-toggle').click();
        await expectSheetClosed(page);
        await expect(page.getByTestId('room-sheet-pill')).toBeVisible({
            timeout: TIMEOUTS.ui,
        });
    });

    test('a short handle drag down leaves the sheet open', async ({ page }) => {
        await enterRandomRoom(page);
        await page.getByTestId('room-panel-toggle').click();
        await expectSheetOpen(page);

        const from = await centre(page.locator('.room-sheet-handle'));
        await page.mouse.move(from.x, from.y);
        await page.mouse.down();
        await page.mouse.move(from.x, from.y + 120, { steps: 6 });
        await page.mouse.up();
        await expectSheetOpen(page);
    });

    test('dragging the pill up opens the sheet', async ({ page }) => {
        await enterRandomRoom(page);
        const pill = page.getByTestId('room-sheet-pill');
        await expect(pill).toBeVisible({ timeout: TIMEOUTS.ui });
        // The pill slides in from below on its first show. A hover waits until
        // the box is stable and receives the pointer, so the centre read next is
        // the pill's resting position, not a point mid-animation.
        await pill.hover();
        const from = await centre(pill);
        await dragPillUp(page, from);
        await expectSheetOpen(page);
        await expect(pill).toBeHidden({ timeout: TIMEOUTS.ui });
    });
});

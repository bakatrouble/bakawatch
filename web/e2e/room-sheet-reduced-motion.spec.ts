// The footer pill under reduced motion: no transition. The rest of the sheet
// footer behaviour lives in room-sheet-edges.spec.ts.
import { expect, test } from '@playwright/test';
import { TIMEOUTS } from './support/config';
import { enterRandomRoom, preferMobileLayout } from './support/helpers';

test.use({ viewport: { width: 390, height: 844 } });

test.describe('bottom sheet footer, reduced motion', () => {
    test.use({ reducedMotion: 'reduce' });

    test.beforeEach(async ({ page }) => {
        await preferMobileLayout(page.context(), 'sheet');
    });

    test('the pill has no transition under reduced motion', async ({ page }) => {
        await enterRandomRoom(page);
        const pill = page.getByRole('button', { name: /^Playlist ·/ });
        await expect(pill).toBeVisible({ timeout: TIMEOUTS.ui });
        expect(await pill.evaluate((el) => getComputedStyle(el).transitionDuration)).toBe('0s');
    });
});

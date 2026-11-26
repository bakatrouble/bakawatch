// The sheet pill sits in the footer row, between the copyright and Terms and conditions.
import { expect, test } from '@playwright/test';
import { TIMEOUTS } from './support/config';
import { enterRandomRoom, preferMobileLayout } from './support/helpers';
import { settlePill } from './support/room-sheet';

test.describe('sheet pill in the footer row', () => {
    test.beforeEach(async ({ page }) => {
        await preferMobileLayout(page.context(), 'sheet');
    });

    // The footer is one row: copyright, pill and Terms on one line, the pill between
    // the two side items and centred with them.
    for (const [width, height] of [
        [360, 740],
        [390, 844],
        [412, 915],
    ] as const) {
        test(`the pill is between the footer's side items at ${width}x${height}`, async ({
            page,
        }) => {
            await page.setViewportSize({ width, height });
            await enterRandomRoom(page);
            await expect(page.getByRole('button', { name: /^Playlist ·/ })).toBeVisible({
                timeout: TIMEOUTS.ui,
            });
            await settlePill(page);
            const row = await page.evaluate(() => {
                const box = (selector: string): DOMRect => {
                    const el = document.querySelector(selector);
                    if (el === null) {
                        throw new Error(`missing ${selector}`);
                    }
                    return el.getBoundingClientRect();
                };
                return {
                    footer: box('.room-footer'),
                    copyright: box('.room-footer p'),
                    pill: box('.room-sheet-pill'),
                    terms: box('.room-footer nav'),
                };
            });
            const centre = (b: DOMRect) => (b.top + b.bottom) / 2;
            expect(row.pill.left).toBeGreaterThanOrEqual(row.copyright.right);
            expect(row.terms.left).toBeGreaterThanOrEqual(row.pill.right);
            expect(Math.abs(centre(row.pill) - centre(row.copyright))).toBeLessThan(1);
            expect(Math.abs(centre(row.terms) - centre(row.copyright))).toBeLessThan(1);
            // One line: every item sits inside the footer's 2.25rem row.
            expect(row.footer.height).toBeCloseTo(36, 0);
            for (const item of [row.copyright, row.pill, row.terms]) {
                expect(item.top).toBeGreaterThanOrEqual(row.footer.top - 0.5);
                expect(item.bottom).toBeLessThanOrEqual(row.footer.bottom + 0.5);
            }
        });
    }
});

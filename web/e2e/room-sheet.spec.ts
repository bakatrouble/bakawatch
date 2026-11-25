// Mobile room layout, bottom-sheet mode (the default): the video stays pinned
// at the top and the sidebar opens as a sheet under it. Opened and closed by
// the header toggle, the X, a handle drag (pointer events) and a content swipe
// (touch events). Phone viewport 390x844.
import { expect, type Locator, type Page, test } from '@playwright/test';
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

interface SheetGeometry {
    viewport: number;
    layoutTop: number;
    layoutBottom: number;
    layoutLeft: number;
    stageTop: number;
    stageBottom: number;
    stageLeft: number;
    stageWidth: number;
    stageHeight: number;
    sheetTop: number;
    sheetBottom: number;
    sheetHeight: number;
    sheetTranslateY: number;
}

/** Boxes of the stage and the sheet, and the sheet's drag offset, in one read. */
function geometry(page: Page): Promise<SheetGeometry> {
    return page.evaluate(() => {
        const box = (selector: string): DOMRect => {
            const el = document.querySelector(selector);
            if (el === null) {
                throw new Error(`missing ${selector}`);
            }
            return el.getBoundingClientRect();
        };
        const sheetEl = document.querySelector('.room-sidebar');
        if (sheetEl === null) {
            throw new Error('missing .room-sidebar');
        }
        const layout = box('.room-layout');
        const stage = box('.room-stage');
        const sheet = box('.room-sidebar');
        return {
            viewport: window.innerHeight,
            layoutTop: layout.top,
            layoutBottom: layout.bottom,
            layoutLeft: layout.left,
            stageTop: stage.top,
            stageBottom: stage.bottom,
            stageLeft: stage.left,
            stageWidth: stage.width,
            stageHeight: stage.height,
            sheetTop: sheet.top,
            sheetBottom: sheet.bottom,
            sheetHeight: sheet.height,
            sheetTranslateY: new DOMMatrix(getComputedStyle(sheetEl).transform).m42,
        };
    });
}

/** Centre of a locator's box, for the mouse. */
async function centre(locator: Locator): Promise<{ x: number; y: number }> {
    const box = await locator.boundingBox();
    if (box === null) {
        throw new Error('no bounding box');
    }
    return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

/** Drag with the mouse from a point down by `distance` px, in steps. */
async function dragDown(page: Page, from: { x: number; y: number }, distance: number) {
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(from.x, from.y + distance, { steps: 12 });
    await page.mouse.up();
}

/**
 * A point of the sheet's title row that is no control: the gap between the
 * Playlist / Logs tabs and the icons on the right. Pointer drags starting on a
 * button do not move the sheet, so the drag must start here.
 */
async function emptyTitleSpot(page: Page): Promise<{ x: number; y: number }> {
    const tabs = await page.locator('.room-sidebar-tabs').boundingBox();
    const actions = await page.locator('.room-sidebar-head > div').last().boundingBox();
    if (tabs === null || actions === null) {
        throw new Error('no title row controls');
    }
    return {
        x: (tabs.x + tabs.width + actions.x) / 2,
        y: tabs.y + tabs.height / 2,
    };
}

/** Dispatch a vertical touch swipe on an element (synthetic touch events). */
function touchSwipeDown(locator: Locator, distance: number): Promise<void> {
    return locator.evaluate((el, dy) => {
        const x = 200;
        const y0 = 400;
        const touch = (y: number) =>
            new Touch({ identifier: 1, target: el, clientX: x, clientY: y });
        const fire = (type: string, y: number | null, ended = false) => {
            const list = y === null ? [] : [touch(y)];
            el.dispatchEvent(
                new TouchEvent(type, {
                    touches: ended ? [] : list,
                    targetTouches: ended ? [] : list,
                    changedTouches: list,
                    bubbles: true,
                    cancelable: true,
                }),
            );
        };
        fire('touchstart', y0);
        for (let step = 1; step <= 8; step += 1) {
            fire('touchmove', y0 + (dy * step) / 8);
        }
        fire('touchend', null, true);
    }, distance);
}

/** The sheet is hidden once it has been closed (collapsed class, display none). */
async function expectSheetClosed(page: Page): Promise<void> {
    await expect(page.locator('.room-sidebar')).toHaveClass(/room-sidebar-collapsed/, {
        timeout: TIMEOUTS.ui,
    });
    await expect(page.locator('.room-sidebar')).toBeHidden();
}

async function expectSheetOpen(page: Page): Promise<void> {
    const sheet = page.locator('.room-sidebar');
    await expect(sheet).not.toHaveClass(/room-sidebar-collapsed/, { timeout: TIMEOUTS.ui });
    await expect(sheet).toBeVisible();
    await expect(sheet).not.toHaveAttribute('inert', '');
}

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
        const from = await centre(pill);
        await page.mouse.move(from.x, from.y);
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

test.describe('sheet watchers tab', () => {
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

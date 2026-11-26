// Shared geometry and sheet-state helpers for the bottom-sheet specs: the
// stage/sheet boxes, mouse drags, synthetic touch swipes, and the open/closed
// assertions. Phone viewport and layout preference stay in each spec.
import { expect, type Locator, type Page } from '@playwright/test';
import { TIMEOUTS } from './config';

export interface SheetGeometry {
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
export function geometry(page: Page): Promise<SheetGeometry> {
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

/**
 * Wait until the sheet pill's CSS transitions have ended. The pill slides in
 * from below on its first show, and `toBeVisible` passes while it is still
 * moving, so a box read right after it reports a point mid-slide.
 */
export async function settlePill(page: Page): Promise<void> {
    await page.locator('.room-sheet-pill').evaluate(async (el) => {
        await Promise.all(el.getAnimations().map((animation) => animation.finished));
    });
}

/** Centre of a locator's box, for the mouse. */
export async function centre(locator: Locator): Promise<{ x: number; y: number }> {
    const box = await locator.boundingBox();
    if (box === null) {
        throw new Error('no bounding box');
    }
    return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
}

/** Drag with the mouse from a point down by `distance` px, in steps. */
export async function dragDown(page: Page, from: { x: number; y: number }, distance: number) {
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
export async function emptyTitleSpot(page: Page): Promise<{ x: number; y: number }> {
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
export function touchSwipeDown(locator: Locator, distance: number): Promise<void> {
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
export async function expectSheetClosed(page: Page): Promise<void> {
    await expect(page.locator('.room-sidebar')).toHaveClass(/room-sidebar-collapsed/, {
        timeout: TIMEOUTS.ui,
    });
    await expect(page.locator('.room-sidebar')).toBeHidden();
}

export async function expectSheetOpen(page: Page): Promise<void> {
    const sheet = page.locator('.room-sidebar');
    await expect(sheet).not.toHaveClass(/room-sidebar-collapsed/, { timeout: TIMEOUTS.ui });
    await expect(sheet).toBeVisible();
    await expect(sheet).not.toHaveAttribute('inert', '');
}

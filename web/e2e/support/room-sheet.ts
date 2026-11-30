// Shared sheet-state helpers for the bottom-sheet specs: mouse drags,
// synthetic touch swipes, and the open/closed assertions. Phone viewport and
// layout preference stay in each spec.
import { type Locator, type Page, expect } from '@playwright/test';

import { TIMEOUTS } from './config';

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

/**
 * The title-row spot once the sheet has stopped moving. The layout transitions
 * for 200ms after the sheet opens, so a spot read during that move can be stale
 * by the time the drag starts. Polls until two reads agree.
 */
export async function settledTitleSpot(page: Page): Promise<{ x: number; y: number }> {
    let last = '';
    await expect
        .poll(
            async () => {
                const spot = await emptyTitleSpot(page);
                const key = `${spot.x},${spot.y}`;
                const stable = key === last;
                last = key;
                return stable;
            },
            { timeout: TIMEOUTS.ui },
        )
        .toBe(true);
    return emptyTitleSpot(page);
}

/** Dispatch a vertical touch swipe on an element (synthetic touch events). */
export function touchSwipeDown(locator: Locator, distance: number): Promise<void> {
    return locator.evaluate((el, dy) => {
        const x = 200;
        const y0 = 400;
        const touch = (y: number) =>
            new Touch({ clientX: x, clientY: y, identifier: 1, target: el });
        const fire = (type: string, y: number | null, ended = false) => {
            const list = y === null ? [] : [touch(y)];
            el.dispatchEvent(
                new TouchEvent(type, {
                    bubbles: true,
                    cancelable: true,
                    changedTouches: list,
                    targetTouches: ended ? [] : list,
                    touches: ended ? [] : list,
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

// Room sidebar layout: the desktop column animates its width, and the narrow
// screen panel pushes the stage left, closes from the visible strip or a
// swipe, and keeps the video playing.
import { expect, type Locator, type Page, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    enterRandomRoom,
    expectMedia,
    expectReady,
    mediaState,
    preferMobileLayout,
    togglePlayback,
} from './support/helpers';

/** Rendered width of an element in CSS pixels. */
function width(locator: Locator): Promise<number> {
    return locator.evaluate((el) => el.getBoundingClientRect().width);
}

interface Geometry {
    viewport: number;
    layoutLeft: number;
    layoutWidth: number;
    panelLeft: number;
    panelWidth: number;
    stageLeft: number;
    trackTransform: string;
}

/** Boxes of the layout, the sidebar panel and the stage, read in one go. */
function geometry(page: Page): Promise<Geometry> {
    return page.evaluate(() => {
        const box = (selector: string): DOMRect => {
            const el = document.querySelector(selector);
            if (el === null) {
                throw new Error(`missing ${selector}`);
            }
            return el.getBoundingClientRect();
        };
        const track = document.querySelector('.room-track');
        if (track === null) {
            throw new Error('missing .room-track');
        }
        const layout = box('.room-layout');
        const panel = box('.room-sidebar');
        const stage = box('.room-main');
        return {
            viewport: window.innerWidth,
            layoutLeft: layout.left,
            layoutWidth: layout.width,
            panelLeft: panel.left,
            panelWidth: panel.width,
            stageLeft: stage.left,
            trackTransform: getComputedStyle(track).transform,
        };
    });
}

/** Dispatch a horizontal swipe on the room layout (touch events, not the mouse). */
function swipe(page: Page, fromX: number, toX: number): Promise<void> {
    return page.locator('.room-layout').evaluate(
        (el, [x0, x1]) => {
            const y = 400;
            const touch = (x: number) =>
                new Touch({ identifier: 1, target: el, clientX: x, clientY: y });
            el.dispatchEvent(
                new TouchEvent('touchstart', {
                    touches: [touch(x0)],
                    targetTouches: [touch(x0)],
                    changedTouches: [touch(x0)],
                    bubbles: true,
                }),
            );
            el.dispatchEvent(
                new TouchEvent('touchmove', {
                    touches: [touch(x1)],
                    targetTouches: [touch(x1)],
                    changedTouches: [touch(x1)],
                    bubbles: true,
                }),
            );
            el.dispatchEvent(
                new TouchEvent('touchend', {
                    touches: [],
                    targetTouches: [],
                    changedTouches: [touch(x1)],
                    bubbles: true,
                }),
            );
        },
        [fromX, toX] as const,
    );
}

test.describe('desktop', () => {
    test('hiding the sidebar animates its width to zero and the stage takes the gap', async ({
        page,
    }) => {
        await createRandomRoom(page);
        const panel = page.locator('.room-sidebar');
        const stage = page.getByRole('region', { name: 'player', exact: true });
        await expect.poll(() => width(panel), { timeout: TIMEOUTS.ui }).toBeGreaterThan(350);
        const openStage = await width(stage);

        await page.getByRole('button', { name: 'Hide panel' }).click();
        await expect.poll(() => width(panel), { timeout: TIMEOUTS.ui }).toBe(0);
        await expect(panel).toHaveAttribute('inert', '');
        // The stage fills the column the panel gave up, gutter included.
        await expect
            .poll(() => width(stage), { timeout: TIMEOUTS.ui })
            .toBeGreaterThan(openStage + 340);
        const layoutRight = await page
            .locator('.room-layout')
            .evaluate((el) => el.getBoundingClientRect().right);
        const stageRight = await stage.evaluate((el) => el.getBoundingClientRect().right);
        expect(Math.abs(layoutRight - stageRight)).toBeLessThan(1);

        await page.getByRole('button', { name: 'Show panel' }).click();
        await expect.poll(() => width(panel), { timeout: TIMEOUTS.ui }).toBeGreaterThan(350);
        await expect.poll(() => width(panel), { timeout: TIMEOUTS.ui }).toBeLessThan(354);
        await expect(panel).not.toHaveAttribute('inert', '');
    });
});

test.describe('desktop sidebar fill', () => {
    test.use({ viewport: { width: 1440, height: 900 } });

    test('the playlist fills the sidebar height and the viewers list sits at its bottom', async ({
        page,
    }) => {
        await createRandomRoom(page);
        await addMedia(page, MEDIA.short);
        await expectReady(page, 0);
        await expect
            .poll(() => width(page.locator('.room-sidebar')), {
                timeout: TIMEOUTS.ui,
            })
            .toBeGreaterThan(350);

        // A short playlist: the space below it must still belong to the playlist.
        const boxes = await page.evaluate(() => {
            const rect = (el: Element | null) => {
                if (el === null) {
                    throw new Error('missing element');
                }
                const r = el.getBoundingClientRect();
                return { top: r.top, bottom: r.bottom, height: r.height };
            };
            return {
                inner: rect(document.querySelector('.room-sidebar-inner')),
                playlist: rect(document.querySelector('[aria-label="playlist"]')),
                viewers: rect(document.querySelector('.room-presence')),
            };
        });
        // The viewers list ends at the sidebar's bottom padding (0.75rem).
        expect(Math.abs(boxes.viewers.bottom - (boxes.inner.bottom - 12))).toBeLessThan(2);
        // The playlist fills the space between the tabs and the viewers (gap 0.5rem).
        expect(Math.abs(boxes.viewers.top - boxes.playlist.bottom - 8)).toBeLessThan(2);
        expect(boxes.playlist.height).toBeGreaterThan(200);
    });
});

test.describe('desktop with reduced motion', () => {
    test.use({ reducedMotion: 'reduce' });

    test('hiding the sidebar is instant', async ({ page }) => {
        await createRandomRoom(page);
        const panel = page.locator('.room-sidebar');
        await page.getByRole('button', { name: 'Hide panel' }).click();
        expect(await panel.evaluate((el) => getComputedStyle(el).transitionDuration)).toBe('0s');
        await expect.poll(() => width(panel), { timeout: TIMEOUTS.ui }).toBe(0);
    });
});

test.describe('narrow screen, side panel layout', () => {
    test.use({ viewport: { width: 390, height: 844 } });

    test.beforeEach(async ({ page }) => {
        await preferMobileLayout(page.context(), 'panel');
    });

    test('the panel pushes the stage left, the strip closes it, playback continues', async ({
        page,
    }) => {
        await enterRandomRoom(page);
        // The add form lives in the panel: open it to add media, then hide it again.
        await page.getByRole('button', { name: 'Show panel' }).click();
        await addMedia(page, MEDIA.long);
        await expectReady(page, 0);
        await expectMedia(page);
        await page.getByRole('button', { name: 'Hide panel' }).click();
        await expect
            .poll(async () => (await geometry(page)).panelLeft, { timeout: TIMEOUTS.ui })
            .toBeGreaterThanOrEqual((await geometry(page)).viewport);

        await togglePlayback(page);
        await expect
            .poll(async () => (await mediaState(page))?.paused ?? true, {
                timeout: TIMEOUTS.playback,
            })
            .toBe(false);

        // Closed: the panel sits past the right edge and is inert.
        const panel = page.locator('.room-sidebar');
        await expect(panel).toHaveAttribute('inert', '');
        const closed = await geometry(page);
        expect(closed.trackTransform).toBe('none');

        // Open: the stage moves left by the panel width plus the gutter.
        await page.getByRole('button', { name: 'Show panel' }).click();
        const open = await geometry(page);
        const expectedPanelWidth = open.viewport * 0.85;
        const expectedStageLeft = closed.stageLeft - expectedPanelWidth - 12;
        await expect
            .poll(async () => Math.abs((await geometry(page)).stageLeft - expectedStageLeft), {
                timeout: TIMEOUTS.ui,
            })
            .toBeLessThan(1);
        const shown = await geometry(page);
        expect(Math.abs(shown.panelWidth - expectedPanelWidth)).toBeLessThan(1);
        // The panel is flush with the layout's right side; the video strip stays on the left.
        expect(
            Math.abs(shown.panelLeft - (shown.layoutLeft + shown.layoutWidth - shown.panelWidth)),
        ).toBeLessThan(1);
        expect(shown.panelLeft - shown.layoutLeft).toBeGreaterThan(20);
        await expect(panel).not.toHaveAttribute('inert', '');
        await expect(panel).toBeFocused();
        await expect(page.locator('.room-main')).toHaveAttribute('inert', '');

        // The video keeps playing while the stage is shifted.
        const beforeShift = (await mediaState(page))?.currentTime ?? 0;
        await expect
            .poll(async () => (await mediaState(page))?.currentTime ?? 0, {
                timeout: TIMEOUTS.playback,
            })
            .toBeGreaterThan(beforeShift + 0.3);

        // Tapping the visible strip closes the panel and does not toggle playback.
        const pausedBeforeTap = (await mediaState(page))?.paused ?? true;
        await page.getByRole('button', { name: 'Close panel' }).click();
        await expect
            .poll(async () => (await geometry(page)).panelLeft, { timeout: TIMEOUTS.ui })
            .toBeGreaterThanOrEqual(closed.viewport);
        await expect(panel).toHaveAttribute('inert', '');
        await expect(page.locator('.room-main')).not.toHaveAttribute('inert', '');
        await expect(page.getByRole('button', { name: 'Show panel' })).toBeFocused();
        expect((await mediaState(page))?.paused ?? true).toBe(pausedBeforeTap);
        expect(pausedBeforeTap).toBe(false);
    });

    test('swipe left opens the panel and swipe right closes it', async ({ page }) => {
        await enterRandomRoom(page);
        const panel = page.locator('.room-sidebar');
        await expect(panel).toHaveAttribute('inert', '');

        await swipe(page, 350, 120);
        await expect
            .poll(async () => (await geometry(page)).panelLeft, { timeout: TIMEOUTS.ui })
            .toBeLessThan((await geometry(page)).viewport);
        await expect(panel).not.toHaveAttribute('inert', '');

        await swipe(page, 120, 350);
        await expect(panel).toHaveAttribute('inert', '', { timeout: TIMEOUTS.ui });
    });
});

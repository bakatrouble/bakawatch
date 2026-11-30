// Room sidebar: on desktop it can be hidden and shown again. On a narrow screen
// the side panel opens over the stage, closes from the visible strip or a
// swipe, and the video keeps playing.
import { expect, type Page, test } from '@playwright/test';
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
    test('hiding the sidebar makes it inert, and showing it makes it usable again', async ({
        page,
    }) => {
        await createRandomRoom(page);
        const panel = page.locator('.room-sidebar');

        await page.getByTestId('room-panel-toggle').click();
        await expect(panel).toHaveAttribute('inert', '', { timeout: TIMEOUTS.ui });

        await page.getByTestId('room-panel-toggle').click();
        await expect(panel).not.toHaveAttribute('inert', '', { timeout: TIMEOUTS.ui });
    });
});

test.describe('narrow screen, side panel layout', () => {
    test.use({ viewport: { width: 390, height: 844 } });

    test.beforeEach(async ({ page }) => {
        await preferMobileLayout(page.context(), 'panel');
    });

    test('the panel opens and closes, and playback continues', async ({ page }) => {
        await enterRandomRoom(page);
        const panel = page.locator('.room-sidebar');
        // The add form lives in the panel: open it to add media, then hide it again.
        await page.getByTestId('room-panel-toggle').click();
        await addMedia(page, MEDIA.long);
        await expectReady(page, 0);
        await expectMedia(page);
        await page.getByTestId('room-panel-toggle').click();

        // Closed: the panel is inert.
        await expect(panel).toHaveAttribute('inert', '', { timeout: TIMEOUTS.ui });

        await togglePlayback(page);
        await expect
            .poll(async () => (await mediaState(page))?.paused ?? true, {
                timeout: TIMEOUTS.playback,
            })
            .toBe(false);

        // Open: the panel takes focus and the stage is inert behind it.
        await page.getByTestId('room-panel-toggle').click();
        await expect(panel).not.toHaveAttribute('inert', '', { timeout: TIMEOUTS.ui });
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
        await page.getByTestId('room-strip-close').click();
        await expect(panel).toHaveAttribute('inert', '', { timeout: TIMEOUTS.ui });
        await expect(page.locator('.room-main')).not.toHaveAttribute('inert', '');
        await expect(page.getByTestId('room-panel-toggle')).toBeFocused();
        expect((await mediaState(page))?.paused ?? true).toBe(pausedBeforeTap);
        expect(pausedBeforeTap).toBe(false);
    });

    test('swipe left opens the panel and swipe right closes it', async ({ page }) => {
        await enterRandomRoom(page);
        const panel = page.locator('.room-sidebar');
        await expect(panel).toHaveAttribute('inert', '');

        await swipe(page, 350, 120);
        await expect(panel).not.toHaveAttribute('inert', '', { timeout: TIMEOUTS.ui });

        await swipe(page, 120, 350);
        await expect(panel).toHaveAttribute('inert', '', { timeout: TIMEOUTS.ui });
    });
});

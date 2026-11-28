import { expect, type Page, test } from '@playwright/test';
import { JELLYFIN, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, expectReady, togglePlayback } from './support/helpers';

// The fake Jellyfin movie with two audio languages and text + image subtitles.
const MOVIE = '00000000000000000000000000005000';

// Rects of the open submenu: the popover, its fixed head and search row, and the list
// body that scrolls, with the bottom of its last row.
async function readLayout(page: Page) {
    return page.evaluate(() => {
        const popover = document.querySelector<HTMLElement>('.skin-settings-menu-popover');
        const body = popover?.querySelector<HTMLElement>('.skin-menu-scroll');
        if (!popover || !body) {
            throw new Error('track list missing');
        }
        // Submenu heads: the back row first, the track search second.
        const heads = popover.querySelectorAll<HTMLElement>('.skin-menu-head');
        const head = heads[0] ?? null;
        const search = heads[1] ?? null;
        const rows = [...body.querySelectorAll<HTMLElement>('[role=menuitemradio]')];
        const last = rows[rows.length - 1];
        const top = (el: HTMLElement | null) => el?.getBoundingClientRect().top ?? null;
        return {
            headRight: head?.getBoundingClientRect().right ?? null,
            rowRight: rows[0]?.getBoundingClientRect().right ?? null,
            rowLeft: rows[0]?.getBoundingClientRect().left ?? null,
            headLeft: head?.getBoundingClientRect().left ?? null,
            popoverTop: popover.getBoundingClientRect().top,
            popoverBottom: popover.getBoundingClientRect().bottom,
            popoverHeight: popover.getBoundingClientRect().height,
            bodyScrollable: body.scrollHeight > body.clientHeight,
            bodyScrollTop: body.scrollTop,
            headTop: top(head),
            searchTop: top(search),
            lastRowBottom: last?.getBoundingClientRect().bottom ?? null,
            bodyBottom: body.getBoundingClientRect().bottom,
        };
    });
}

// The popover animates its size (250 ms). Animations advance on frames, so wait over
// animation frames until none is left running, then measure.
async function settle(page: Page): Promise<void> {
    await expect
        .poll(
            () =>
                page.evaluate(
                    () =>
                        new Promise<number>((resolve) => {
                            requestAnimationFrame(() =>
                                requestAnimationFrame(() =>
                                    resolve(
                                        document
                                            .querySelector<HTMLElement>(
                                                '.skin-settings-menu-popover',
                                            )
                                            ?.getAnimations().length ?? -1,
                                    ),
                                ),
                            );
                        }),
                ),
            { timeout: TIMEOUTS.ui },
        )
        .toBe(0);
}

test('track submenus fit their rows, pin the head and search, and scroll the list below', async ({
    page,
}) => {
    await createRandomRoom(page);
    await addMedia(page, `${JELLYFIN.base}/web/#/details?id=${MOVIE}`);
    await expectReady(page, 0);
    await togglePlayback(page);

    await page.locator('.skin-settings-menu-trigger').click();

    let sawWidthChange = false; // a view switch that changes the popup's height
    for (const view of ['Audio', 'Captions'] as const) {
        await page.getByRole('menuitem', { name: new RegExp(`^${view}`) }).click();
        // Opening the view changes the popover's size, which must animate.

        // Sample the popup over 600 ms of frames: its centre and width.
        const motion = await page.evaluate(
            () =>
                new Promise<{
                    widths: number[];
                    heights: number[];
                    centreSpread: number;
                    largestStep: number;
                    opacities: number[];
                    offsets: number[];
                }>((resolve) => {
                    const centres: number[] = [];
                    const widths: number[] = [];
                    const heights: number[] = [];
                    const opacities: number[] = [];
                    const offsets: number[] = [];
                    const start = performance.now();
                    const tick = (): void => {
                        const popover = document.querySelector<HTMLElement>(
                            '.skin-settings-menu-popover',
                        );
                        if (popover) {
                            const box = popover.getBoundingClientRect();
                            centres.push(box.left + box.width / 2);
                            widths.push(Math.round(box.width));
                            heights.push(Math.round(box.height));
                            // The entering page (the submenu column) fades and slides in.
                            const page = popover.querySelector<HTMLElement>(
                                ':scope > .skin-menu-column',
                            );
                            if (page) {
                                const style = getComputedStyle(page);
                                opacities.push(Number(style.opacity));
                                // Tailwind's translate-x-* sets the `translate` property.
                                offsets.push(parseFloat(style.translate.split(' ')[0]) || 0);
                            }
                        }
                        if (performance.now() - start < 600) {
                            requestAnimationFrame(tick);
                            return;
                        }
                        let largestStep = 0;
                        for (let i = 1; i < centres.length; i += 1) {
                            largestStep = Math.max(
                                largestStep,
                                Math.abs(centres[i] - centres[i - 1]),
                            );
                        }
                        resolve({
                            widths,
                            heights,
                            opacities,
                            offsets,
                            centreSpread: Math.max(...centres) - Math.min(...centres),
                            largestStep,
                        });
                    };
                    tick();
                }),
        );
        // No horizontal jump while it animates: the centre never moves more per frame than
        // the width does (near the player's edge it follows the clamp as the width grows).
        let widthStep = 0;
        for (let i = 1; i < motion.widths.length; i += 1) {
            widthStep = Math.max(widthStep, Math.abs(motion.widths[i] - motion.widths[i - 1]));
        }
        expect(motion.largestStep, JSON.stringify(motion)).toBeLessThanOrEqual(widthStep + 2);
        // The page fades and slides: opacity and horizontal offset pass through intermediate values.
        const kids = await page.evaluate(() =>
            [...(document.querySelector('.skin-settings-menu-popover')?.children ?? [])].map(
                (c) => c.tagName + '.' + (c as HTMLElement).className.toString(),
            ),
        );
        expect(motion.opacities.length, JSON.stringify(kids)).toBeGreaterThan(0);
        expect(Math.min(...motion.opacities), JSON.stringify(motion)).toBeLessThan(0.9);
        expect(Math.max(...motion.offsets) - Math.min(...motion.offsets)).toBeGreaterThan(4);
        // When the height changes, it passes through intermediate sizes (it animates).
        const distinct = new Set(motion.heights).size;
        const span = Math.max(...motion.heights) - Math.min(...motion.heights);
        if (span > 4) {
            sawWidthChange = true;
        }
        if (span > 4) {
            expect(distinct, JSON.stringify(motion)).toBeGreaterThanOrEqual(4);
        }
        await expect(
            page.getByRole('menu', { name: 'Tracks' }).getByRole('menuitemradio').first(),
        ).toBeVisible({ timeout: TIMEOUTS.ui });
        await settle(page);

        // The fixture's few tracks fit: every row sits inside the popover.
        const fits = await readLayout(page);
        expect(fits.bodyScrollable).toBe(false);
        expect(fits.lastRowBottom ?? 0).toBeLessThanOrEqual(fits.popoverBottom);
        // Rows span the same width as the heads above them.
        expect(Math.abs((fits.rowRight ?? 0) - (fits.headRight ?? 0))).toBeLessThan(1);
        // The Back row spans the head too, like the rows do.
        const back = await page.locator('[data-menu-back]').boundingBox();
        const headBox = await page.locator('.skin-menu-head').first().boundingBox();
        expect(Math.abs((back?.width ?? 0) - (headBox?.width ?? 0))).toBeLessThan(1);
        expect(Math.abs((fits.rowLeft ?? 0) - (fits.headLeft ?? 0))).toBeLessThan(1);

        if (view === 'Captions') {
            // Add rows in the page so the list overflows. The head and search must not
            // move when the list scrolls, and the last row must be reachable.
            await page.locator('.skin-menu-scroll').evaluate((body) => {
                const list = body.querySelector('[role=menu][aria-label=Tracks]');
                const row = list?.querySelector<HTMLElement>('[role=menuitemradio]');
                if (!list || !row) {
                    throw new Error('no track rows to clone');
                }
                for (let i = 0; i < 20; i += 1) {
                    list.appendChild(row.cloneNode(true));
                }
            });
            await settle(page);
            const before = await readLayout(page);
            expect(before.bodyScrollable).toBe(true);
            // With the scrollbar showing, the rows still reach the heads' right edge.
            expect(Math.abs((before.rowRight ?? 0) - (before.headRight ?? 0))).toBeLessThan(1);

            await page.locator('.skin-menu-scroll').evaluate((body) => {
                body.scrollTop = body.scrollHeight;
            });
            const after = await readLayout(page);
            expect(after.bodyScrollTop).toBeGreaterThan(0);
            expect(after.headTop).toBe(before.headTop);
            expect(after.searchTop).toBe(before.searchTop);
            expect(after.lastRowBottom ?? 0).toBeLessThanOrEqual(after.bodyBottom + 0.5);
        }

        await page.screenshot({ path: `/tmp/opencode/track-menu-${view.toLowerCase()}.png` });
        await page.locator('[data-menu-back]').click();
    }
    // At least one of the view switches changes the height, so the animation was exercised.
    expect(sawWidthChange, String(sawWidthChange)).toBe(true);
});

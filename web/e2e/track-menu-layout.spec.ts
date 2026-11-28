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
    // The popup's open animation scales it: measure once that has settled.
    await settle(page);

    let sawWidthChange = false; // a view switch that changes the popup's height
    for (const view of ['Audio', 'Captions'] as const) {
        await page.getByRole('menuitem', { name: new RegExp(`^${view}`) }).click();
        // Opening the view changes the popover's size, which must animate.
        // Sample the popup over 600 ms of frames: its right edge, size, the Back row and the page.
        const motion = await page.evaluate(
            () =>
                new Promise<{
                    widths: number[];
                    heights: number[];
                    rights: number[];
                    backWidths: number[];
                    opacities: number[];
                    offsets: number[];
                    pageRightOffsets: number[];
                }>((resolve) => {
                    const sample = {
                        widths: [] as number[],
                        heights: [] as number[],
                        rights: [] as number[],
                        backWidths: [] as number[],
                        opacities: [] as number[],
                        offsets: [] as number[],
                        pageRightOffsets: [] as number[],
                    };
                    const start = performance.now();
                    const tick = (): void => {
                        const popover = document.querySelector<HTMLElement>(
                            '.skin-settings-menu-popover',
                        );
                        if (popover) {
                            const box = popover.getBoundingClientRect();
                            sample.widths.push(Math.round(box.width));
                            sample.heights.push(Math.round(box.height));
                            // Relative to the control bar: the bar scales in when the controls show, and
                            // the popup scales with it.
                            const barEl =
                                document.querySelector<HTMLElement>('.skin-control-bar-pill');
                            const barRight = barEl ? barEl.getBoundingClientRect().right : 0;
                            sample.rights.push(Math.round((box.right - barRight) * 10) / 10);
                            // The entering page (the submenu column) fades and slides in.
                            const page = popover.querySelector<HTMLElement>(
                                ':scope > .skin-menu-column',
                            );
                            if (page) {
                                // The page's place relative to the popup's right edge: the slide
                                // ends at this place, which must not move while the popup grows.
                                const style = getComputedStyle(page);
                                // Without the slide's own translate: the slide is the motion.
                                const slideX = parseFloat(style.translate.split(' ')[0]) || 0;
                                sample.pageRightOffsets.push(
                                    Math.round(
                                        (box.right -
                                            (page.getBoundingClientRect().right - slideX)) *
                                            10,
                                    ) / 10,
                                );
                                sample.opacities.push(Number(style.opacity));
                                // Tailwind's translate-x-* sets the `translate` property.
                                sample.offsets.push(parseFloat(style.translate.split(' ')[0]) || 0);
                            }
                        }
                        const back = document.querySelector<HTMLElement>('[data-menu-back]');
                        if (back) {
                            sample.backWidths.push(
                                Math.round(back.getBoundingClientRect().width * 10) / 10,
                            );
                        }
                        if (performance.now() - start < 600) {
                            requestAnimationFrame(tick);
                            return;
                        }
                        resolve(sample);
                    };
                    tick();
                }),
        );
        // The popup is aligned to the control bar's right edge: that edge does not move while the
        // popup grows or shrinks (it grows to the left).
        expect(
            Math.max(...motion.rights) - Math.min(...motion.rights),
            JSON.stringify(motion.rights),
        ).toBeLessThan(1);
        // The page's final place is fixed to the popup's right edge while the popup grows.
        if (motion.pageRightOffsets.length > 0) {
            expect(
                Math.max(...motion.pageRightOffsets) - Math.min(...motion.pageRightOffsets),
                JSON.stringify(motion.pageRightOffsets),
            ).toBeLessThan(1);
        }
        // The pages are laid out at their final width: the Back row does not change width while
        // the popup grows over it.
        if (motion.backWidths.length > 0) {
            expect(
                Math.max(...motion.backWidths) - Math.min(...motion.backWidths),
                JSON.stringify(motion.backWidths),
            ).toBeLessThan(1);
        }
        // The page fades and slides: opacity and horizontal offset pass through intermediate values.
        const kids = await page.evaluate(() =>
            [...(document.querySelector('.skin-settings-menu-popover')?.children ?? [])].map(
                (c) => c.tagName + '.' + (c as HTMLElement).className.toString(),
            ),
        );
        expect(motion.opacities.length, JSON.stringify(kids)).toBeGreaterThan(0);
        expect(Math.min(...motion.opacities), JSON.stringify(motion)).toBeLessThan(0.9);
        expect(Math.max(...motion.offsets) - Math.min(...motion.offsets)).toBeGreaterThan(4);
        // When the width changes, it passes through intermediate widths too, also on the first
        // switch after opening (the first change once the menu is open used to jump).
        const widthSpan = Math.max(...motion.widths) - Math.min(...motion.widths);
        if (widthSpan > 4) {
            expect(
                new Set(motion.widths).size,
                JSON.stringify(motion.widths),
            ).toBeGreaterThanOrEqual(4);
        }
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

        // Right-aligned with the control bar's content edge (inside its right padding).
        const aligned = await page.evaluate(() => {
            const popover = document.querySelector<HTMLElement>('.skin-settings-menu-popover');
            const bar = document.querySelector<HTMLElement>('.skin-control-bar-pill');
            if (!popover || !bar) {
                return null;
            }
            const padRight = parseFloat(getComputedStyle(bar).paddingRight) || 0;
            return {
                popRight: popover.getBoundingClientRect().right,
                barEdge: bar.getBoundingClientRect().right - padRight,
            };
        });
        expect(aligned, 'control bar found').not.toBeNull();
        expect(Math.abs((aligned?.popRight ?? 0) - (aligned?.barEdge ?? 0))).toBeLessThan(1);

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

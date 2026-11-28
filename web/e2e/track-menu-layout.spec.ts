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
        const body = popover?.querySelector<HTMLElement>('.skin-track-menu-body');
        if (!popover || !body) {
            throw new Error('track list missing');
        }
        const head = popover.querySelector<HTMLElement>('.skin-submenu-head');
        const search = popover.querySelector<HTMLElement>('.skin-track-menu-head');
        const rows = [...body.querySelectorAll<HTMLElement>('[role=menuitemradio]')];
        const last = rows[rows.length - 1];
        const top = (el: HTMLElement | null) => el?.getBoundingClientRect().top ?? null;
        return {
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

    for (const view of ['Audio', 'Captions'] as const) {
        await page.getByRole('menuitem', { name: new RegExp(`^${view}`) }).click();
        // Opening the view changes the popover's size, which must animate.
        await expect
            .poll(() =>
                page.evaluate(() =>
                    (
                        document.querySelector('.skin-settings-menu-popover')?.getAnimations() ?? []
                    ).some((a) => a instanceof CSSTransition && a.transitionProperty === 'height'),
                ),
            )
            .toBe(true);
        await expect(
            page.getByRole('menu', { name: 'Tracks' }).getByRole('menuitemradio').first(),
        ).toBeVisible({ timeout: TIMEOUTS.ui });
        await settle(page);

        // The fixture's few tracks fit: every row sits inside the popover.
        const fits = await readLayout(page);
        expect(fits.bodyScrollable).toBe(false);
        expect(fits.lastRowBottom ?? 0).toBeLessThanOrEqual(fits.popoverBottom);

        if (view === 'Captions') {
            // Add rows in the page so the list overflows. The head and search must not
            // move when the list scrolls, and the last row must be reachable.
            await page.locator('.skin-track-menu-body').evaluate((body) => {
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

            await page.locator('.skin-track-menu-body').evaluate((body) => {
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
});

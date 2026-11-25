// Room header layout on phone and landscape viewports: the copy button sits on
// the room title's row, the header row count is fixed by design, the media name
// is never cut, the account label is capped, and icon buttons keep a touch
// target of about 44px on coarse pointers. Checks use DOM boxes only.
import { type BrowserContext, expect, type Page, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    enterRandomRoom,
    expectReady,
    registerViaApi,
    uniqueTag,
} from './support/helpers';

interface Viewport {
    name: string;
    width: number;
    height: number;
    /** Phone layout: below the sm breakpoint (640px). */
    phone: boolean;
}

const VIEWPORTS: Viewport[] = [
    { name: '360x800', width: 360, height: 800, phone: true },
    { name: '390x844', width: 390, height: 844, phone: true },
    { name: '412x915', width: 412, height: 915, phone: true },
    { name: '844x390', width: 844, height: 390, phone: false },
];

type Auth = 'anonymous' | 'short-name' | 'long-name';

const AUTHS: Auth[] = ['anonymous', 'short-name', 'long-name'];

/**
 * A room with one media item. The add-media field lives in the panel, which
 * starts closed on phones, so the panel opens first when it is closed.
 */
async function roomWithMedia(page: Page): Promise<void> {
    await enterRandomRoom(page);
    const toggle = page.getByRole('button', { name: /^(Show|Hide) panel$/ });
    await expect(toggle).toBeVisible({ timeout: TIMEOUTS.ui });
    if ((await toggle.getAttribute('aria-label')) === 'Show panel') {
        await toggle.click();
    }
    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);
}

/** Signs the context in as a user with the given kind of name. */
async function signIn(context: BrowserContext, auth: Auth): Promise<void> {
    if (auth === 'anonymous') {
        return;
    }
    const prefix = auth === 'short-name' ? 'short' : 'long-name-user';
    await registerViaApi(context, uniqueTag(prefix));
}

interface HeaderMetrics {
    /** Visible header rows: brand and controls may share one, the title row and status row follow. */
    rows: number;
    /** The copy button overlaps the room title's vertical band. */
    copySharesTitleRow: boolean;
    /** Horizontal distance between the title's right edge and the copy button. */
    copyGap: number;
    /** The media link renders its full text without truncation. */
    mediaFits: boolean;
    /** Width of the account button, or null when the page is anonymous. */
    accountWidth: number | null;
    /** The page is no wider than the viewport. */
    noHorizontalOverflow: boolean;
}

async function readHeader(page: Page, signedIn: boolean): Promise<HeaderMetrics> {
    return page.evaluate((isSignedIn) => {
        const q = (selector: string): HTMLElement | null =>
            document.querySelector<HTMLElement>(selector);
        const header = q('.room-header');
        const title = q('h1.room-header-title');
        const copy = q('button[aria-label="Copy room link"]');
        const status = q('.room-header-status');
        const controls = q('.room-header-controls');
        const brand = q('.room-header-brand');
        const media = q('.room-header-media-link') ?? status?.lastElementChild;
        // Signed in, the account dropdown is the first button of the account group.
        const account = isSignedIn
            ? (controls?.querySelector<HTMLElement>(':scope > div button') ?? null)
            : null;
        if (!header || !title || !copy || !status || !controls || !brand || !media) {
            throw new Error('room header is not rendered');
        }
        const boxes = [brand, title.parentElement, status, controls]
            .filter((el): el is HTMLElement => el !== null)
            .map((el) => el.getBoundingClientRect())
            .sort((a, b) => a.top - b.top);
        let rows = 0;
        let rowBottom = Number.NEGATIVE_INFINITY;
        for (const box of boxes) {
            if (box.top >= rowBottom - 1) {
                rows += 1;
                rowBottom = box.bottom;
            } else {
                rowBottom = Math.max(rowBottom, box.bottom);
            }
        }
        const titleBox = title.getBoundingClientRect();
        const copyBox = copy.getBoundingClientRect();
        return {
            rows,
            copySharesTitleRow: copyBox.top < titleBox.bottom && copyBox.bottom > titleBox.top,
            copyGap: copyBox.left - titleBox.right,
            mediaFits: media.scrollWidth <= media.clientWidth,
            accountWidth: account ? account.getBoundingClientRect().width : null,
            noHorizontalOverflow: document.documentElement.scrollWidth <= window.innerWidth,
        };
    }, signedIn);
}

for (const viewport of VIEWPORTS) {
    for (const auth of AUTHS) {
        test(`header layout at ${viewport.name}, ${auth}`, async ({ page }) => {
            await page.setViewportSize({ width: viewport.width, height: viewport.height });
            await signIn(page.context(), auth);
            await roomWithMedia(page);
            await expect(page.locator('.room-header-media-link')).toContainText('short.webm', {
                timeout: TIMEOUTS.ui,
            });

            const metrics = await readHeader(page, auth !== 'anonymous');

            expect(metrics.noHorizontalOverflow).toBe(true);
            expect(metrics.copySharesTitleRow).toBe(true);
            expect(metrics.copyGap).toBeGreaterThanOrEqual(0);
            expect(metrics.copyGap).toBeLessThanOrEqual(10);
            expect(metrics.mediaFits).toBe(true);
            // Phone: brand and controls, then the title row, then the status row.
            // Landscape phone and up: everything on one row.
            expect(metrics.rows).toBe(viewport.phone ? 3 : 1);
            if (auth === 'long-name') {
                expect(metrics.accountWidth).not.toBeNull();
                expect(metrics.accountWidth ?? Number.POSITIVE_INFINITY).toBeLessThanOrEqual(145);
            }
        });
    }
}

test.describe('coarse pointer hit area', () => {
    test.use({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });

    test('header icon buttons have a 44px hit area on touch screens', async ({ page }) => {
        await enterRandomRoom(page);
        const coarse = await page.evaluate(() => matchMedia('(pointer: coarse)').matches);
        expect(coarse).toBe(true);

        const copy = page.getByRole('button', { name: 'Copy room link', exact: true });
        const toggle = page.getByRole('button', { name: /^(Show|Hide) panel$/ });
        for (const button of [copy, toggle]) {
            const size = await button.evaluate((el) => {
                const style = getComputedStyle(el, '::before');
                return { width: parseFloat(style.width), height: parseFloat(style.height) };
            });
            expect(size.width).toBeGreaterThanOrEqual(40);
            expect(size.height).toBeGreaterThanOrEqual(40);
        }
    });
});

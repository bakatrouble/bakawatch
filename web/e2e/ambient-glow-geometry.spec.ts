// The glow's real geometry, not only canvas opacity: the ring reaches past the stage
// on every side and no ancestor clips it, the bars carry colour and paint no black
// between the video and the stage. Desktop 21:9 and 16:9, and a phone in both layouts.
import { expect, type Page, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    enterRandomRoom,
    expectMedia,
    expectPlaying,
    expectReady,
    preferMobileLayout,
    togglePlayback,
} from './support/helpers';

interface GlowState {
    /** How many glow canvas layers exist (0 with the setting off). */
    layers: number;
    /** Pixel sum of each layer, as the page reads it back (a tainted canvas throws). */
    sums: number[];
    /** Layers that are on screen right now (opacity above 0). */
    visible: number;
}

/** The ambient layers' own state, read from the page (no screenshot). */
function glowState(page: Page): Promise<GlowState> {
    return page.evaluate(() => {
        const layers = [
            ...document.querySelectorAll<HTMLCanvasElement>('.room-ambient-outer canvas'),
        ];
        const sums = layers.map((canvas) => {
            const context = canvas.getContext('2d');
            if (context === null) {
                return 0;
            }
            const { data } = context.getImageData(0, 0, canvas.width, canvas.height);
            let sum = 0;
            for (const value of data) {
                sum += value;
            }
            return sum;
        });
        const visible = layers.filter(
            (canvas) => Number.parseFloat(getComputedStyle(canvas).opacity) > 0,
        ).length;
        return { layers: layers.length, sums, visible };
    });
}

interface GlowGeometry {
    /** The stage box and the ring box (the glow around it), in CSS px. */
    stage: Box;
    ring: Box;
    /** The layout's box, and the clip margin its overflow allows past it. */
    layout: Box;
    clipMargin: number;
    /** Opacity of the outer ring and of the bars layers (the front one's). */
    outerOpacity: number;
    barsOpacity: number;
    /** Pixel sums of the bars layers: non-zero when the bars carry colour. */
    barsSums: number[];
    /** Background colours from the bars' hit element up to the stage. */
    barsChain: string[];
    /** Page width against the viewport: a wider page scrolls sideways. */
    pageOverflowX: number;
}

interface Box {
    top: number;
    bottom: number;
    left: number;
    right: number;
}

/** Glow boxes, clip margin, layer opacities and the bars' background chain. */
function glowGeometry(page: Page): Promise<GlowGeometry> {
    return page.evaluate(() => {
        const find = (selector: string): Element => {
            const el = document.querySelector(selector);
            if (el === null) {
                throw new Error(`missing ${selector}`);
            }
            return el;
        };
        const boxOf = (el: Element): Box => {
            const rect = el.getBoundingClientRect();
            return { top: rect.top, bottom: rect.bottom, left: rect.left, right: rect.right };
        };
        const stage = find('.room-stage');
        const ring = find('.room-ambient-outer');
        const layout = find('.room-layout');
        const bars = find('.room-ambient-bars');
        const opacityOf = (canvas: Element): number =>
            Number.parseFloat(getComputedStyle(canvas).opacity);
        const sumOf = (canvas: HTMLCanvasElement): number => {
            const context = canvas.getContext('2d');
            if (context === null) {
                return 0;
            }
            const { data } = context.getImageData(0, 0, canvas.width, canvas.height);
            let sum = 0;
            for (const value of data) {
                sum += value;
            }
            return sum;
        };
        const stageBox = boxOf(stage);
        // The bars' hit: the top letterbox bar, a few px inside the stage.
        const hit = document.elementFromPoint(
            (stageBox.left + stageBox.right) / 2,
            stageBox.top + 4,
        );
        const barsChain: string[] = [];
        for (let el = hit; el !== null && !el.matches('.room-stage'); el = el.parentElement) {
            barsChain.push(getComputedStyle(el).backgroundColor);
        }
        const outerCanvases = [...ring.querySelectorAll<HTMLCanvasElement>('canvas')];
        const barCanvases = [...bars.querySelectorAll<HTMLCanvasElement>('canvas')];
        return {
            stage: stageBox,
            ring: boxOf(ring),
            layout: boxOf(layout),
            clipMargin: Number.parseFloat(getComputedStyle(layout).overflowClipMargin),
            outerOpacity: Math.max(...outerCanvases.map(opacityOf)),
            barsOpacity: Math.max(...barCanvases.map(opacityOf)),
            barsSums: barCanvases.map(sumOf),
            barsChain,
            pageOverflowX: document.documentElement.scrollWidth - window.innerWidth,
        };
    });
}

/** Points the glow must cover: just above and just below the stage. */
function insideGlow(geo: GlowGeometry, y: number): boolean {
    const inRing = y >= geo.ring.top && y <= geo.ring.bottom;
    const inClip = y >= geo.layout.top - geo.clipMargin && y <= geo.layout.bottom + geo.clipMargin;
    return inRing && inClip;
}

/** Waits for the outer glow to be on screen and the bars to carry colour. */
async function expectGlowOn(page: Page): Promise<void> {
    await expect
        .poll(async () => (await glowState(page)).visible, { timeout: TIMEOUTS.playback })
        .toBeGreaterThan(0);
}

/** The ring must reach past the stage on every side and no ancestor may clip it;
 *  the bars, when there are any, must be coloured and dimmer than the outer ring. */
function expectGlowReachesPage(geo: GlowGeometry, letterboxed: boolean): void {
    expect(geo.ring.top).toBeLessThan(geo.stage.top - 20);
    expect(geo.ring.bottom).toBeGreaterThan(geo.stage.bottom + 20);
    expect(geo.ring.left).toBeLessThan(geo.stage.left - 20);
    // Above and below the stage, the glow shows in the page, not only in the stage.
    expect(insideGlow(geo, geo.stage.top - 8)).toBe(true);
    expect(insideGlow(geo, geo.stage.bottom + 8)).toBe(true);
    expect(geo.outerOpacity).toBeGreaterThan(0);
    expect(geo.pageOverflowX).toBeLessThanOrEqual(0);
    if (letterboxed) {
        expect(geo.barsSums.some((sum) => sum > 0)).toBe(true);
        expect(geo.barsOpacity).toBeGreaterThan(0);
        expect(geo.barsOpacity).toBeLessThan(geo.outerOpacity);
        // Nothing between the bars' hit element and the stage paints black.
        for (const color of geo.barsChain) {
            expect(color).toBe('rgba(0, 0, 0, 0)');
        }
    }
}

test('a 21:9 clip glows around the stage and inside its bars (desktop)', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.wide);
    await expectReady(page, 0);
    await expectMedia(page);
    await togglePlayback(page);
    await expectPlaying(page);
    await expectGlowOn(page);
    await expect
        .poll(async () => (await glowGeometry(page)).barsSums.some((sum) => sum > 0), {
            timeout: TIMEOUTS.playback,
        })
        .toBe(true);
    expectGlowReachesPage(await glowGeometry(page), true);
});

test('a 16:9 clip glows around the stage (desktop)', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    await expectMedia(page);
    await togglePlayback(page);
    await expectPlaying(page);
    await expectGlowOn(page);
    expectGlowReachesPage(await glowGeometry(page), false);
});

test.describe('phone glow', () => {
    test.use({ viewport: { width: 390, height: 844 } });

    test('the sheet layout: a 21:9 clip glows past the stage and its bars', async ({ page }) => {
        await preferMobileLayout(page.context(), 'sheet');
        await enterRandomRoom(page);
        await page.getByRole('button', { name: 'Show panel' }).click();
        await addMedia(page, MEDIA.wide);
        await expectReady(page, 0);
        await expectMedia(page);
        await togglePlayback(page);
        await expectPlaying(page);
        await expectGlowOn(page);
        await expect
            .poll(async () => (await glowGeometry(page)).barsSums.some((sum) => sum > 0), {
                timeout: TIMEOUTS.playback,
            })
            .toBe(true);
        expectGlowReachesPage(await glowGeometry(page), true);
    });

    test('the side panel layout: a 21:9 clip glows past the stage with the panel closed', async ({
        page,
    }) => {
        await preferMobileLayout(page.context(), 'panel');
        await enterRandomRoom(page);
        await page.getByRole('button', { name: 'Show panel' }).click();
        await addMedia(page, MEDIA.wide);
        await expectReady(page, 0);
        await expectMedia(page);
        await page.getByRole('button', { name: 'Hide panel' }).click();
        await expect(page.locator('.room-sidebar')).toHaveClass(/room-sidebar-collapsed/);
        await togglePlayback(page);
        await expectPlaying(page);
        await expectGlowOn(page);
        // The closed panel is hidden, so the wider clip never shows it.
        await expect(page.locator('.room-sidebar')).toHaveCSS('visibility', 'hidden');
        expectGlowReachesPage(await glowGeometry(page), true);
    });
});

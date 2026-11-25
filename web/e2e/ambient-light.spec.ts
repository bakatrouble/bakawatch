// Ambient light: the page around the stage, and the letterbox bars inside it,
// glow with colors sampled from the video's current frame. On by default per
// device; Off leaves no canvas and no sampling. Sources whose pixels cannot be
// read (a cross-origin clip without CORS; a YouTube iframe needs the network)
// keep the glow off instead of showing a broken or black canvas.
import { expect, type Page, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import {
    AMBIENT_LIGHT_KEY,
    addMedia,
    createRandomRoom,
    enterRandomRoom,
    expectMedia,
    expectPlaying,
    expectReady,
    mediaState,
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

function settingsDialog(page: Page) {
    return page.getByRole('dialog', { name: 'Settings', exact: true });
}

async function chooseAmbient(page: Page, label: 'On' | 'Off'): Promise<void> {
    await page.getByRole('button', { name: 'Preferences', exact: true }).click();
    const dialog = settingsDialog(page);
    await expect(dialog).toBeVisible({ timeout: TIMEOUTS.ui });
    await dialog.getByRole('button', { name: label, exact: true }).click();
    await expect(dialog.getByRole('button', { name: label, exact: true })).toHaveAttribute(
        'aria-pressed',
        'true',
    );
    await dialog.getByRole('button', { name: 'Done', exact: true }).click();
    await expect(dialog).toBeHidden();
}

test('the glow samples the playing clip, and Off removes it without a reload', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    await expectMedia(page);

    // On by default: the layers are mounted, and the item's first frame is
    // sampled once even before play (a paused video keeps the frame it shows).
    expect(await page.evaluate((key) => localStorage.getItem(key), AMBIENT_LIGHT_KEY)).toBeNull();
    await expect(page.locator('.room-ambient-outer canvas')).toHaveCount(2);
    await expect(page.locator('.room-stage')).toHaveAttribute('data-ambient', 'on');
    await expect
        .poll(async () => (await glowState(page)).sums.some((sum) => sum > 0), {
            timeout: TIMEOUTS.playback,
        })
        .toBe(true);

    await togglePlayback(page);
    await expectPlaying(page);
    await expect
        .poll(async () => (await glowState(page)).visible, { timeout: TIMEOUTS.playback })
        .toBeGreaterThan(0);
    const sampled = await glowState(page);
    expect(sampled.sums.some((sum) => sum > 0)).toBe(true);

    // Off applies to the open room at once: no canvas, no sampling.
    await chooseAmbient(page, 'Off');
    await expect(page.locator('.room-ambient')).toHaveCount(0);
    await expect(page.locator('.room-stage')).toHaveAttribute('data-ambient', 'off');
    expect(await page.evaluate((key) => localStorage.getItem(key), AMBIENT_LIGHT_KEY)).toBe('off');

    // It stays off across a reload.
    await page.reload();
    await expect(page.locator('.room-stage')).toBeVisible({ timeout: TIMEOUTS.ui });
    await expect(page.locator('.room-ambient')).toHaveCount(0);

    // Back on, again without a reload, and it samples the playing clip.
    await chooseAmbient(page, 'On');
    await expect(page.locator('.room-ambient-outer canvas')).toHaveCount(2);
    await togglePlayback(page);
    await expectPlaying(page);
    await expect
        .poll(async () => (await glowState(page)).sums.some((sum) => sum > 0), {
            timeout: TIMEOUTS.playback,
        })
        .toBe(true);
});

test('a 21:9 clip glows inside the letterbox bars, behind the video', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.wide);
    await expectReady(page, 0);
    await expectMedia(page);
    await togglePlayback(page);
    await expectPlaying(page);

    const bars = page.locator('.room-ambient-bars');
    await expect(bars).toHaveCount(1);
    // The bars glow sits inside the stage, under the video.
    expect(await bars.evaluate((el) => el.closest('.room-stage') !== null)).toBe(true);
    await expect
        .poll(
            () =>
                bars
                    .locator('canvas')
                    .evaluateAll((layers) =>
                        layers.some(
                            (canvas) =>
                                Number.parseFloat(getComputedStyle(canvas).opacity) > 0 &&
                                Number.parseFloat(getComputedStyle(canvas).opacity) < 1,
                        ),
                    ),
            { timeout: TIMEOUTS.playback },
        )
        .toBe(true);

    const geometry = await page.evaluate(() => {
        const stage = document.querySelector('.room-stage');
        if (stage === null) {
            throw new Error('missing stage');
        }
        const box = stage.getBoundingClientRect();
        const hit = document.elementFromPoint(box.left + box.width / 2, box.top + 8);
        return {
            stageWidth: box.width,
            stageHeight: box.height,
            // The stage paints above the ring glow around it.
            stageAboveRing: getComputedStyle(stage).zIndex === '1',
            // The 21:9 picture inside a 16:9 stage.
            pictureHeight: (box.width * 9) / 21,
            hitInPlayer: hit !== null && hit.closest('.room-player-box') !== null,
            hitInGlow: hit !== null && hit.closest('.room-ambient') !== null,
        };
    });
    // A real letterbox: black above and below the picture.
    expect(geometry.stageHeight - geometry.pictureHeight).toBeGreaterThan(40);
    expect(geometry.stageAboveRing).toBe(true);
    // The top bar shows the video element, not the glow on top of it.
    expect(geometry.hitInGlow).toBe(false);
    expect(geometry.hitInPlayer).toBe(true);

    // The bars carry sampled colors of their own.
    const barPixels = await bars.locator('canvas').evaluateAll((layers) =>
        layers.map((element) => {
            const canvas = element as HTMLCanvasElement;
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
        }),
    );
    expect(barPixels.some((sum) => sum > 0)).toBe(true);
});

test('a cross-origin clip without CORS keeps the glow off but still plays', async ({ page }) => {
    // A direct item from a host without CORS headers: the player asks for it in
    // CORS mode, the host refuses, and the source is retried plainly. Playback
    // works; the frames cannot be read, so the glow stays off.
    await createRandomRoom(page);
    await addMedia(page, MEDIA.shortNoCors);
    await expectReady(page, 0);
    await expectMedia(page);
    await togglePlayback(page);
    await expectPlaying(page);

    // The refused CORS load is retried without the attribute, and playback
    // carries on; the frames stay unreadable, so nothing is drawn.
    await expect
        .poll(() => page.evaluate(() => document.querySelector('video')?.crossOrigin ?? null), {
            timeout: TIMEOUTS.playback,
        })
        .toBeNull();
    const before = (await mediaState(page))?.currentTime ?? 0;
    await expect
        .poll(async () => (await mediaState(page))?.currentTime ?? 0, {
            timeout: TIMEOUTS.playback,
        })
        .toBeGreaterThan(before + 0.3);
    expect((await glowState(page)).layers).toBe(2);
    expect((await glowState(page)).visible).toBe(0);
});

test.describe('reduced motion', () => {
    test.use({ reducedMotion: 'reduce' });

    test('the glow is a still: no cross-fade and one sample per item', async ({ page }) => {
        await createRandomRoom(page);
        await addMedia(page, MEDIA.long);
        await expectReady(page, 0);
        await expectMedia(page);
        await togglePlayback(page);
        await expectPlaying(page);

        const layers = page.locator('.room-ambient-outer canvas');
        await expect(layers).toHaveCount(2);
        await expect
            .poll(
                () =>
                    layers.evaluateAll((canvases) =>
                        canvases.some(
                            (canvas) =>
                                Number.parseFloat(getComputedStyle(canvas).opacity) > 0 &&
                                getComputedStyle(canvas).transitionDuration === '0s',
                        ),
                    ),
                { timeout: TIMEOUTS.playback },
            )
            .toBe(true);
    });
});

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

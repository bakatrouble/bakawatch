// Ambient light decisions, kept free of the DOM so the node vitest suite covers
// them: whether a frame may be sampled at all, whether a source's pixels can be
// read back without tainting the canvas, and the cadence (a still under reduced
// motion). RoomStage.vue owns the canvases, the timers and the drawing.

/** The sampled frame the glow is made of: 16×9 is all a heavy blur needs. */
export const AMBIENT_SAMPLE_WIDTH = 16;
export const AMBIENT_SAMPLE_HEIGHT = 9;

/** Sampling cadence while playing: ~5 fps. The glow never needs more. */
const AMBIENT_SAMPLE_INTERVAL_MS = 200;

/** A frame whose brightest channel stays under this is black: it leaves no glow. */
const AMBIENT_DARK_THRESHOLD = 8;

interface SamplerState {
    /** The device setting (Settings dialog). */
    enabled: boolean;
    /** The page is visible; a hidden tab does no work. */
    visible: boolean;
    /** The media element is playing, so the frame moves. */
    paused: boolean;
    /** The source's pixels can be read (see canReadSource). */
    readable: boolean;
}

/** True when a new frame may be sampled: setting on, tab visible, video playing,
 *  pixels readable. A paused video keeps the frame it last showed. */
export function shouldSampleFrame(state: SamplerState): boolean {
    return state.enabled && state.visible && !state.paused && state.readable;
}

/** True when a sample is due: throttled while playing, once per source as a
 *  still under reduced motion. */
export function sampleDue(
    elapsedMs: number,
    reducedMotion: boolean,
    sampledThisSource: boolean,
): boolean {
    if (reducedMotion) {
        return !sampledThisSource;
    }
    return elapsedMs >= AMBIENT_SAMPLE_INTERVAL_MS;
}

/** True when the source can be drawn into a canvas and read back from it.
 *  Cross-origin sources taint the canvas unless the media element loaded them in
 *  CORS mode, so plain direct items from hosts without CORS headers are skipped
 *  (the glow is off for them instead of a broken canvas). MSE and local sources
 *  are same-origin (blob:), so the relay path and HLS always qualify. */
export function canReadSource(
    src: string,
    crossOrigin: string | null,
    pageOrigin: string,
): boolean {
    if (src === '') {
        return false;
    }
    if (src.startsWith('blob:') || src.startsWith('data:')) {
        return true;
    }
    const url = parseUrl(src, pageOrigin);
    if (!url) {
        return false;
    }
    if (url.origin === pageOrigin) {
        return true;
    }
    return crossOrigin === 'anonymous' || crossOrigin === 'use-credentials';
}

function parseUrl(src: string, pageOrigin: string): URL | null {
    try {
        return new URL(src, pageOrigin);
    } catch {
        return null;
    }
}

/** The brightest channel in a sampled frame (0 for black or empty pixels). */
function brightestChannel(pixels: Uint8ClampedArray): number {
    let brightest = 0;
    for (let index = 0; index < pixels.length; index += 4) {
        const red = pixels[index] ?? 0;
        const green = pixels[index + 1] ?? 0;
        const blue = pixels[index + 2] ?? 0;
        brightest = Math.max(brightest, red, green, blue);
        if (brightest === 255) {
            break;
        }
    }
    return brightest;
}

/** True when the frame has any light to glow with (a black frame glows nothing). */
export function frameHasLight(pixels: Uint8ClampedArray): boolean {
    return brightestChannel(pixels) >= AMBIENT_DARK_THRESHOLD;
}

/** The part of a 2D context the sampler reads. */
interface PixelSource {
    getImageData: (
        x: number,
        y: number,
        width: number,
        height: number,
    ) => { data: Uint8ClampedArray };
}

/** The sampled pixels, or null when the canvas is tainted (a SecurityError):
 *  the browser refused the read, so that source gets no glow. */
export function readFramePixels(
    source: PixelSource,
    width: number,
    height: number,
): Uint8ClampedArray | null {
    try {
        return source.getImageData(0, 0, width, height).data;
    } catch {
        // Tainted canvas: cross-origin frame without CORS.
        return null;
    }
}

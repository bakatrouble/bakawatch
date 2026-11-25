// Pointer gestures for the player skin: a single click toggles playback, a
// double click toggles fullscreen (mouse) or seeks by region (touch), and a
// touch tap shows or hides the controls.
import { onBeforeUnmount } from 'vue';
import type { SkinFeedbackEmits } from './useSkinFeedback';

// Two clicks this close together are a double click (fullscreen).
const DOUBLE_CLICK_MS = 350;

export interface SkinGestureOptions {
    // The skin root containing the video and the controls: the feedback root
    // itself is display: contents, so pointer geometry comes from its parent.
    surface: () => HTMLElement | null;
    togglePaused: () => void;
    seekStep: (seconds: number) => void;
    toggleFullscreen: () => void;
    emit: SkinFeedbackEmits;
}

export function useSkinGestures(options: SkinGestureOptions) {
    let pendingClick: number | null = null;
    let lastTapAt = 0;
    let lastTapX = 0;
    let downAt = 0;
    let downX = 0;
    let downY = 0;
    let downPointerType = '';

    function regionOf(clientX: number, rect: DOMRect): 'left' | 'center' | 'right' {
        const frac = (clientX - rect.left) / rect.width;
        if (frac < 1 / 3) {
            return 'left';
        }
        if (frac > 2 / 3) {
            return 'right';
        }
        return 'center';
    }

    function onPointerDown(event: PointerEvent): void {
        downAt = Date.now();
        downX = event.clientX;
        downY = event.clientY;
        downPointerType = event.pointerType;
    }

    function onPointerUp(event: PointerEvent): void {
        // Only the primary button (left mouse, touch, pen contact) acts; a right or middle
        // click does not toggle playback.
        if (event.button !== 0) {
            return;
        }
        const dt = Date.now() - downAt;
        const moved = Math.hypot(event.clientX - downX, event.clientY - downY);
        if (dt > 250 || moved > 12) {
            return;
        }
        // The feedback root is display: contents and a sibling of the video, so pointer input is
        // taken from the skin root, which contains the video and the controls.
        const surface = options.surface();
        if (!surface) {
            return;
        }
        const rect = surface.getBoundingClientRect();
        const region = regionOf(event.clientX, rect);
        const now = Date.now();
        const isDouble =
            now - lastTapAt < DOUBLE_CLICK_MS && Math.abs(event.clientX - lastTapX) < 40;
        lastTapAt = now;
        lastTapX = event.clientX;
        if (downPointerType === 'mouse') {
            // Only the click layer over the video acts. A double click enters fullscreen and
            // does not toggle playback a second time; a single click toggles playback.
            if ((event.target as Element | null)?.hasAttribute?.('data-click-layer')) {
                // A single click acts only once the double-click window has passed, so a double
                // click cancels both clicks.
                if (pendingClick !== null) {
                    window.clearTimeout(pendingClick);
                    pendingClick = null;
                }
                if (isDouble) {
                    options.toggleFullscreen();
                } else {
                    pendingClick = window.setTimeout(() => {
                        pendingClick = null;
                        options.togglePaused();
                    }, DOUBLE_CLICK_MS);
                }
            }
            return;
        }
        if (isDouble) {
            if (region === 'left') {
                options.seekStep(-10);
            } else if (region === 'right') {
                options.seekStep(10);
            } else {
                options.toggleFullscreen();
            }
        } else {
            options.emit('toggle-controls');
        }
    }

    onBeforeUnmount(() => {
        if (pendingClick !== null) {
            window.clearTimeout(pendingClick);
            pendingClick = null;
        }
    });

    return { onPointerDown, onPointerUp };
}

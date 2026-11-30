// Pointer gestures for the player skin: a single click toggles playback, a
// double click toggles fullscreen (mouse) or seeks by region (touch), and a
// touch tap shows or hides the controls.
import { onBeforeUnmount } from 'vue';

import type { SkinFeedbackEmits } from './useSkinFeedback';

// Two clicks this close together are a double click (fullscreen).
const DOUBLE_CLICK_MS = 350;

interface SkinGestureOptions {
    // The skin root containing the video and the controls: the feedback root
    // itself is display: contents, so pointer geometry comes from its parent.
    surface: () => HTMLElement | null;
    togglePaused: () => void;
    seekStep: (seconds: number) => void;
    toggleFullscreen: () => void;
    emit: SkinFeedbackEmits;
}

interface GestureState {
    downAt: number;
    downPointerType: string;
    downX: number;
    downY: number;
    lastTapAt: number;
    lastTapX: number;
    pendingClick: number | null;
}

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

function isTap(event: PointerEvent, state: GestureState): boolean {
    // Only the primary button (left mouse, touch, pen contact) acts; a right or middle
    // click does not toggle playback.
    if (event.button !== 0) {
        return false;
    }
    const dt = Date.now() - state.downAt;
    const moved = Math.hypot(event.clientX - state.downX, event.clientY - state.downY);
    return dt <= 250 && moved <= 12;
}

function doubleClickOf(event: PointerEvent, state: GestureState): boolean {
    const now = Date.now();
    const isDouble =
        now - state.lastTapAt < DOUBLE_CLICK_MS && Math.abs(event.clientX - state.lastTapX) < 40;
    state.lastTapAt = now;
    state.lastTapX = event.clientX;
    return isDouble;
}

function handleTouchUp(
    region: 'left' | 'center' | 'right',
    isDouble: boolean,
    options: SkinGestureOptions,
): void {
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

export function useSkinGestures(options: SkinGestureOptions) {
    const state: GestureState = {
        downAt: 0,
        downPointerType: '',
        downX: 0,
        downY: 0,
        lastTapAt: 0,
        lastTapX: 0,
        pendingClick: null,
    };

    function onPointerDown(event: PointerEvent): void {
        state.downAt = Date.now();
        state.downX = event.clientX;
        state.downY = event.clientY;
        state.downPointerType = event.pointerType;
    }

    function handleMouseUp(event: PointerEvent, isDouble: boolean): void {
        // Only the click layer over the video acts. A double click enters fullscreen and
        // does not toggle playback a second time; a single click toggles playback.
        if (!(event.target as Element | null)?.hasAttribute?.('data-click-layer')) {
            return;
        }
        // A single click acts only once the double-click window has passed, so a double
        // click cancels both clicks.
        if (state.pendingClick !== null) {
            window.clearTimeout(state.pendingClick);
            state.pendingClick = null;
        }
        if (isDouble) {
            options.toggleFullscreen();
        } else {
            state.pendingClick = window.setTimeout(() => {
                state.pendingClick = null;
                options.togglePaused();
            }, DOUBLE_CLICK_MS);
        }
    }

    function onPointerUp(event: PointerEvent): void {
        if (!isTap(event, state)) {
            return;
        }
        // The feedback root is display: contents and a sibling of the video, so pointer input is
        // taken from the skin root, which contains the video and the controls.
        const surface = options.surface();
        if (!surface) {
            return;
        }
        const region = regionOf(event.clientX, surface.getBoundingClientRect());
        const isDouble = doubleClickOf(event, state);
        if (state.downPointerType === 'mouse') {
            handleMouseUp(event, isDouble);
        } else {
            handleTouchUp(region, isDouble, options);
        }
    }

    onBeforeUnmount(() => {
        if (state.pendingClick !== null) {
            window.clearTimeout(state.pendingClick);
            state.pendingClick = null;
        }
    });

    return { onPointerDown, onPointerUp };
}

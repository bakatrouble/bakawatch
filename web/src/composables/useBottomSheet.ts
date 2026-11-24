// Drag-to-close for the room sidebar as a bottom sheet (narrow screens, sheet
// layout). The sheet follows the finger from the grab areas (handle and title
// row, pointer events) and from the content when it is scrolled to the top
// (touch events). On release it snaps open or closed by distance and speed.
// The CSS owns the open/closed look; this owns the drag offset and the
// collapse once the close animation has ended.

import { useMediaQuery } from '@vueuse/core';
import { computed, onBeforeUnmount, type Ref, ref, watch } from 'vue';

// Release past this share of the sheet's height closes it.
export const SHEET_CLOSE_FRACTION = 0.4;
// A downward release faster than this (px per ms) closes it whatever the distance.
export const SHEET_FLICK_PX_PER_MS = 0.5;

export interface SheetRelease {
    /** How far the sheet has been dragged down, in px. */
    offset: number;
    /** The sheet's height, in px. */
    height: number;
    /** The last move's speed, in px per ms; positive is downward. */
    velocity: number;
}

/** Snap decision: close when dragged far enough down or flicked down. */
export function shouldCloseSheet({ offset, height, velocity }: SheetRelease): boolean {
    if (offset <= 0) {
        return false;
    }
    return offset >= height * SHEET_CLOSE_FRACTION || velocity > SHEET_FLICK_PX_PER_MS;
}

export interface BottomSheetOptions {
    /** The sidebar element that is the sheet. */
    sheetEl: Ref<HTMLElement | null>;
    /** The sheet's scrolling body; its top is the swipe-to-close area. */
    bodyEl: Ref<HTMLElement | null>;
    /** true while the sheet layout is in use. */
    enabled: Ref<boolean>;
    /** true while the sheet is hidden. */
    collapsed: Ref<boolean>;
}

const CONTROL_SELECTOR = 'button, a, input, select, textarea';

export function useBottomSheet(options: BottomSheetOptions) {
    const reducedMotion = useMediaQuery('(prefers-reduced-motion: reduce)');
    const offset = ref(0);
    const dragging = ref(false);
    let closing = false;
    let tracking: 'pointer' | 'touch' | 'touch-armed' | null = null;
    let startY = 0;
    let lastY = 0;
    let lastT = 0;
    let velocity = 0;

    const sheetStyle = computed(() =>
        options.enabled.value
            ? {
                  transform: `translateY(${offset.value}px)`,
                  transition: dragging.value ? 'none' : undefined,
              }
            : {},
    );

    function active(): boolean {
        return options.enabled.value && !options.collapsed.value && !closing;
    }

    function sheetHeight(): number {
        return options.sheetEl.value?.offsetHeight ?? 0;
    }

    function startDrag(y: number, t: number): void {
        dragging.value = true;
        startY = y;
        lastY = y;
        lastT = t;
        velocity = 0;
        offset.value = 0;
    }

    function track(y: number, t: number): void {
        const dt = t - lastT;
        if (dt > 0) {
            velocity = (y - lastY) / dt;
        }
        lastY = y;
        lastT = t;
        offset.value = Math.min(Math.max(0, y - startY), sheetHeight());
    }

    function finishClose(): void {
        closing = false;
        offset.value = 0;
        options.collapsed.value = true;
    }

    // Animates the sheet down to its full height, then collapses it. The
    // transitionend wait is skipped when there is nothing to animate.
    function animateClose(): void {
        closing = true;
        dragging.value = false;
        const el = options.sheetEl.value;
        const target = sheetHeight();
        if (el === null || reducedMotion.value || Math.abs(target - offset.value) < 1) {
            finishClose();
            return;
        }
        const onEnd = (event: TransitionEvent): void => {
            if (event.target !== el || event.propertyName !== 'transform') {
                return;
            }
            el.removeEventListener('transitionend', onEnd);
            finishClose();
        };
        el.addEventListener('transitionend', onEnd);
        offset.value = target;
    }

    function release(): void {
        tracking = null;
        dragging.value = false;
        const height = sheetHeight();
        if (shouldCloseSheet({ offset: offset.value, height, velocity })) {
            animateClose();
        } else {
            offset.value = 0;
        }
    }

    /** Closes the sheet with the same animation a swipe uses. */
    function close(): void {
        if (!active()) {
            return;
        }
        animateClose();
    }

    // Handle and title row: pointer events, captured so the drag keeps
    // following the pointer outside the grab area. Buttons inside the row
    // (the sidebar tabs, the X) keep their clicks.
    const grab = {
        pointerdown(event: PointerEvent): void {
            if (
                !active() ||
                (event.target instanceof Element && event.target.closest(CONTROL_SELECTOR))
            ) {
                return;
            }
            tracking = 'pointer';
            startDrag(event.clientY, event.timeStamp);
            (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
        },
        pointermove(event: PointerEvent): void {
            if (tracking === 'pointer') {
                track(event.clientY, event.timeStamp);
            }
        },
        pointerup(): void {
            if (tracking === 'pointer') {
                release();
            }
        },
        pointercancel(): void {
            if (tracking === 'pointer') {
                release();
            }
        },
    };

    // Content: a downward swipe closes the sheet only while the body is
    // scrolled to the top; otherwise the touch scrolls the body as usual.
    function onBodyTouchStart(event: TouchEvent): void {
        const body = options.bodyEl.value;
        const touch = event.touches[0];
        if (!active() || body === null || touch === undefined || body.scrollTop > 0) {
            tracking = null;
            return;
        }
        tracking = 'touch-armed';
        startY = touch.clientY;
        lastY = touch.clientY;
        lastT = event.timeStamp;
    }

    function onBodyTouchMove(event: TouchEvent): void {
        const body = options.bodyEl.value;
        const touch = event.touches[0];
        if (tracking === null || tracking === 'pointer' || body === null || touch === undefined) {
            return;
        }
        if (body.scrollTop > 0) {
            tracking = null;
            return;
        }
        if (tracking === 'touch-armed') {
            if (touch.clientY <= startY) {
                return;
            }
            // First downward move at the top: the sheet takes over from here.
            tracking = 'touch';
            startDrag(touch.clientY, event.timeStamp);
        }
        event.preventDefault();
        track(touch.clientY, event.timeStamp);
    }

    function onBodyTouchEnd(): void {
        if (tracking === 'touch') {
            release();
        }
        tracking = null;
    }

    function attach(el: HTMLElement | null): void {
        el?.addEventListener('touchstart', onBodyTouchStart, { passive: true });
        el?.addEventListener('touchmove', onBodyTouchMove, { passive: false });
        el?.addEventListener('touchend', onBodyTouchEnd);
        el?.addEventListener('touchcancel', onBodyTouchEnd);
    }

    function detach(el: HTMLElement | null): void {
        el?.removeEventListener('touchstart', onBodyTouchStart);
        el?.removeEventListener('touchmove', onBodyTouchMove);
        el?.removeEventListener('touchend', onBodyTouchEnd);
        el?.removeEventListener('touchcancel', onBodyTouchEnd);
    }

    watch(
        options.bodyEl,
        (el, prev) => {
            detach(prev ?? null);
            attach(el);
        },
        { immediate: true },
    );

    watch(options.collapsed, (collapsed) => {
        if (collapsed) {
            offset.value = 0;
            dragging.value = false;
        }
    });

    onBeforeUnmount(() => detach(options.bodyEl.value));

    return { sheetStyle, grab, close, dragging };
}

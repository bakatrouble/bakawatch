// Drag-to-close for the room sidebar as a bottom sheet (narrow screens, sheet
// layout). The sheet follows the finger from the grab areas (handle and title
// row, pointer events) and from the content when it is scrolled to the top
// (touch events). On release it snaps open or closed by distance and speed.
// A closed sheet opens from its footer pill by a drag up, following the finger.
//
// The drag distance is one value, `offset` (px the sheet is pulled down from its
// open position). It is written to the layout as --sheet-drag: the stage grows by
// it and the sheet's top edge moves down by the same amount (RoomLayout.css), so
// the video always ends where the sheet begins. The layout transitions the
// variable when a release animates, and the close waits for that transition.

import { useMediaQuery } from '@vueuse/core';
import { computed, nextTick, onBeforeUnmount, type Ref, ref, watch } from 'vue';

// Release past this share of the sheet's height closes it.
export const SHEET_CLOSE_FRACTION = 0.4;
// A downward release faster than this (px per ms) closes it whatever the distance.
export const SHEET_FLICK_PX_PER_MS = 0.5;
// A drag up from the closed sheet's pill starts after this many px.
export const PILL_DRAG_PX = 8;

export interface SheetRelease {
    /** How far the sheet is pulled down from its open position, in px. */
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

/** Snap decision for a closed sheet dragged up from its pill: open when it is
 * pulled up far enough, or flicked up. */
export function shouldOpenSheet({ offset, height, velocity }: SheetRelease): boolean {
    return offset <= height * (1 - SHEET_CLOSE_FRACTION) || velocity < -SHEET_FLICK_PX_PER_MS;
}

export interface BottomSheetOptions {
    /** The sidebar element that is the sheet. */
    sheetEl: Ref<HTMLElement | null>;
    /** The layout element that carries --sheet-drag and transitions it. */
    layoutEl: Ref<HTMLElement | null>;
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
    let tracking: 'pointer' | 'touch' | 'touch-armed' | 'pill' | null = null;
    let startY = 0;
    let lastY = 0;
    let lastT = 0;
    let velocity = 0;
    let pillOpened = false;
    let pillDragged = false;
    let pillUp = 0;

    // Read by RoomLayout.css: the stage and the sheet follow this one value.
    const layoutStyle = computed(() => ({ '--sheet-drag': `${offset.value}px` }));

    function active(): boolean {
        return options.enabled.value && !options.collapsed.value && !closing;
    }

    // The sheet's full height. Pulling it down shortens the sheet (the stage takes
    // the space), so the rendered height plus the pull is the full height.
    function sheetHeight(): number {
        return (options.sheetEl.value?.offsetHeight ?? 0) + offset.value;
    }

    function startDrag(y: number, t: number): void {
        dragging.value = true;
        startY = y;
        lastY = y;
        lastT = t;
        velocity = 0;
        offset.value = 0;
    }

    function measure(y: number, t: number): void {
        const dt = t - lastT;
        if (dt > 0) {
            velocity = (y - lastY) / dt;
        }
        lastY = y;
        lastT = t;
    }

    function track(y: number, t: number): void {
        measure(y, t);
        offset.value = Math.min(Math.max(0, y - startY), sheetHeight());
    }

    function finishClose(): void {
        closing = false;
        offset.value = 0;
        options.collapsed.value = true;
    }

    // Animates the sheet down to its full height, then collapses it. The wait
    // is the layout's --sheet-drag transition; it is skipped when there is nothing
    // to animate or under reduced motion (the layout does not transition then).
    function animateClose(): void {
        closing = true;
        dragging.value = false;
        const el = options.layoutEl.value;
        const target = sheetHeight();
        if (el === null || reducedMotion.value || Math.abs(target - offset.value) < 1) {
            finishClose();
            return;
        }
        const onEnd = (event: TransitionEvent): void => {
            if (event.target !== el || event.propertyName !== '--sheet-drag') {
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
    // (the sidebar tabs, the icons, the X) keep their clicks.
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

    // Pill on the closed sheet: a drag up opens the sheet and follows the finger.
    // Below the threshold it is a tap, which the click handles.
    async function openFromPill(): Promise<void> {
        options.collapsed.value = false;
        dragging.value = true;
        await nextTick();
        if (tracking === 'pill') {
            offset.value = Math.max(0, sheetHeight() - pillUp);
        }
    }

    const pill = {
        pointerdown(event: PointerEvent): void {
            if (!options.enabled.value || !options.collapsed.value || closing) {
                return;
            }
            tracking = 'pill';
            pillOpened = false;
            pillDragged = false;
            startY = event.clientY;
            lastY = event.clientY;
            lastT = event.timeStamp;
            velocity = 0;
            (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
        },
        pointermove(event: PointerEvent): void {
            if (tracking !== 'pill') {
                return;
            }
            pillUp = startY - event.clientY;
            if (!pillOpened) {
                if (pillUp < PILL_DRAG_PX) {
                    return;
                }
                pillOpened = true;
                pillDragged = true;
                void openFromPill();
            }
            measure(event.clientY, event.timeStamp);
            if (sheetHeight() > 0) {
                offset.value = Math.min(Math.max(0, sheetHeight() - pillUp), sheetHeight());
            }
        },
        pointerup(): void {
            if (tracking !== 'pill') {
                return;
            }
            tracking = null;
            if (!pillOpened) {
                return;
            }
            dragging.value = false;
            const open = shouldOpenSheet({
                offset: offset.value,
                height: sheetHeight(),
                velocity,
            });
            if (open) {
                offset.value = 0;
            } else {
                animateClose();
            }
        },
        pointercancel(): void {
            pill.pointerup();
        },
    };

    /** Opens the closed sheet the way a completed drag up does: it starts pulled
     *  down by its full height, and the layout's --sheet-drag transition takes it to
     *  0, so the sheet rises from the footer. The start pose is set without a
     *  transition, and the layout is read once so the browser commits it first. */
    async function slideOpen(onOpen: () => void): Promise<void> {
        dragging.value = true;
        onOpen();
        await nextTick();
        offset.value = sheetHeight();
        await nextTick();
        options.layoutEl.value?.getBoundingClientRect();
        dragging.value = false;
        offset.value = 0;
    }

    /** The pill's click: a tap opens the sheet with the slide-up; the click after a
     *  drag does nothing. Off the sheet layout, or under reduced motion, it just opens. */
    function pillClick(onOpen: () => void): void {
        if (pillDragged) {
            pillDragged = false;
            return;
        }
        if (!options.enabled.value || reducedMotion.value) {
            onOpen();
            return;
        }
        void slideOpen(onOpen);
    }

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
        if (
            tracking === null ||
            tracking === 'pointer' ||
            tracking === 'pill' ||
            body === null ||
            touch === undefined
        ) {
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

    return { layoutStyle, grab, pill, pillClick, close, dragging };
}

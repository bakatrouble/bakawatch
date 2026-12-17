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
import { type Ref, computed, nextTick, onBeforeUnmount, ref, watch } from 'vue';

// Release past this share of the sheet's height closes it.
const SHEET_CLOSE_FRACTION = 0.4;
// A downward release faster than this (px per ms) closes it whatever the distance.
const SHEET_FLICK_PX_PER_MS = 0.5;
// A drag up from the closed sheet's pill starts after this many px.
const PILL_DRAG_PX = 8;
// The close waits for the layout's 200 ms --sheet-drag transition; this is twice that, so a
// close whose transition never reports its end still finishes.
const CLOSE_FALLBACK_MS = 400;

interface SheetRelease {
    /** How far the sheet is pulled down from its open position, in px. */
    offset: number;
    /** The sheet's height, in px. */
    height: number;
    /** The last move's speed, in px per ms; positive is downward. */
    velocity: number;
}

/** Snap decision: close when dragged far enough down or flicked down. */
function shouldCloseSheet({ offset, height, velocity }: SheetRelease): boolean {
    if (offset <= 0) {
        return false;
    }
    return offset >= height * SHEET_CLOSE_FRACTION || velocity > SHEET_FLICK_PX_PER_MS;
}

/** Snap decision for a closed sheet dragged up from its pill: open when it is
 * pulled up far enough, or flicked up. */
function shouldOpenSheet({ offset, height, velocity }: SheetRelease): boolean {
    return offset <= height * (1 - SHEET_CLOSE_FRACTION) || velocity < -SHEET_FLICK_PX_PER_MS;
}

interface BottomSheetOptions {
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

type SheetTracking = 'pointer' | 'touch' | 'touch-armed' | 'pill' | null;

interface SheetState {
    closing: boolean;
    dragging: Ref<boolean>;
    lastT: number;
    lastY: number;
    offset: Ref<number>;
    pillDragged: boolean;
    pillOpened: boolean;
    pillUp: number;
    startY: number;
    tracking: SheetTracking;
    velocity: number;
}

function createSheetState(): SheetState {
    return {
        closing: false,
        dragging: ref(false),
        lastT: 0,
        lastY: 0,
        offset: ref(0),
        pillDragged: false,
        pillOpened: false,
        pillUp: 0,
        startY: 0,
        tracking: null,
        velocity: 0,
    };
}

function createSheet(options: BottomSheetOptions) {
    const state = createSheetState();
    const reducedMotion = useMediaQuery('(prefers-reduced-motion: reduce)');
    // Read by RoomLayout.css: the stage and the sheet follow this one value.
    const layoutStyle = computed(() => ({ '--sheet-drag': `${state.offset.value}px` }));

    const sheet = {
        active(): boolean {
            return options.enabled.value && !options.collapsed.value && !state.closing;
        },
        // Animates the sheet down to its full height, then collapses it. The wait
        // is the layout's --sheet-drag transition, which ends or is cancelled, or
        // a fallback timer when neither comes (the element was hidden mid-way).
        // It is skipped when there is nothing to animate or under reduced motion
        // (the layout does not transition then).
        animateClose(): void {
            state.closing = true;
            state.dragging.value = false;
            const el = options.layoutEl.value;
            const target = sheet.sheetHeight();
            if (el === null || reducedMotion.value || Math.abs(target - state.offset.value) < 1) {
                sheet.finishClose();
                return;
            }
            let fallback: ReturnType<typeof setTimeout> | null = null;
            const settle = (): void => {
                el.removeEventListener('transitionend', onEnd);
                el.removeEventListener('transitioncancel', onEnd);
                if (fallback !== null) {
                    clearTimeout(fallback);
                }
                sheet.finishClose();
            };
            const onEnd = (event: TransitionEvent): void => {
                if (event.target !== el || event.propertyName !== '--sheet-drag') {
                    return;
                }
                settle();
            };
            el.addEventListener('transitionend', onEnd);
            el.addEventListener('transitioncancel', onEnd);
            fallback = setTimeout(settle, CLOSE_FALLBACK_MS);
            state.offset.value = target;
        },
        attach(el: HTMLElement | null): void {
            el?.addEventListener('touchstart', sheet.onBodyTouchStart, { passive: true });
            el?.addEventListener('touchmove', sheet.onBodyTouchMove, { passive: false });
            el?.addEventListener('touchend', sheet.onBodyTouchEnd);
            el?.addEventListener('touchcancel', sheet.onBodyTouchEnd);
        },
        /** Closes the sheet with the same animation a swipe uses. */
        close(): void {
            if (!sheet.active()) {
                return;
            }
            sheet.animateClose();
        },
        // A first downward move at the top: the sheet takes over from here.
        continueBodyTouch(event: TouchEvent, touch: Touch): void {
            if (state.tracking === 'touch-armed') {
                if (touch.clientY <= state.startY) {
                    return;
                }
                state.tracking = 'touch';
                sheet.startDrag(touch.clientY, event.timeStamp);
            }
            event.preventDefault();
            sheet.track(touch.clientY, event.timeStamp);
        },
        detach(el: HTMLElement | null): void {
            el?.removeEventListener('touchstart', sheet.onBodyTouchStart);
            el?.removeEventListener('touchmove', sheet.onBodyTouchMove);
            el?.removeEventListener('touchend', sheet.onBodyTouchEnd);
            el?.removeEventListener('touchcancel', sheet.onBodyTouchEnd);
        },
        finishClose(): void {
            state.closing = false;
            state.offset.value = 0;
            options.collapsed.value = true;
        },
        measure(y: number, time: number): void {
            const dt = time - state.lastT;
            if (dt > 0) {
                state.velocity = (y - state.lastY) / dt;
            }
            state.lastY = y;
            state.lastT = time;
        },
        onBodyTouchEnd(): void {
            if (state.tracking === 'touch') {
                sheet.release();
            }
            state.tracking = null;
        },
        // Content: a downward swipe closes the sheet only while the body is
        // scrolled to the top; otherwise the touch scrolls the body as usual.
        onBodyTouchMove(event: TouchEvent): void {
            const body = options.bodyEl.value;
            const [touch] = event.touches;
            if (
                state.tracking === null ||
                state.tracking === 'pointer' ||
                state.tracking === 'pill' ||
                body === null ||
                touch === undefined
            ) {
                return;
            }
            if (body.scrollTop > 0) {
                state.tracking = null;
                return;
            }
            sheet.continueBodyTouch(event, touch);
        },
        onBodyTouchStart(event: TouchEvent): void {
            const body = options.bodyEl.value;
            const [touch] = event.touches;
            if (!sheet.active() || body === null || touch === undefined || body.scrollTop > 0) {
                state.tracking = null;
                return;
            }
            state.tracking = 'touch-armed';
            state.startY = touch.clientY;
            state.lastY = touch.clientY;
            state.lastT = event.timeStamp;
        },
        // Pill on the closed sheet: a drag up opens the sheet and follows the
        // finger. Below the threshold it is a tap, which the click handles.
        async openFromPill(): Promise<void> {
            options.collapsed.value = false;
            state.dragging.value = true;
            await nextTick();
            if (state.tracking === 'pill') {
                state.offset.value = Math.max(0, sheet.sheetHeight() - state.pillUp);
            }
        },
        /** The pill's click: a tap opens the sheet with the slide-up; the click
         *  after a drag does nothing. Off the sheet layout, or under reduced
         *  motion, it just opens. */
        pillClick(onOpen: () => void): void {
            if (state.pillDragged) {
                state.pillDragged = false;
                return;
            }
            if (!options.enabled.value || reducedMotion.value) {
                onOpen();
                return;
            }
            void sheet.slideOpen(onOpen);
        },
        release(): void {
            state.tracking = null;
            state.dragging.value = false;
            const height = sheet.sheetHeight();
            if (
                shouldCloseSheet({ height, offset: state.offset.value, velocity: state.velocity })
            ) {
                sheet.animateClose();
            } else {
                state.offset.value = 0;
            }
        },
        reset(): void {
            state.offset.value = 0;
            state.dragging.value = false;
        },
        // The sheet's full height. Pulling it down shortens the sheet (the stage
        // takes the space), so the rendered height plus the pull is the full
        // height.
        sheetHeight(): number {
            return (options.sheetEl.value?.offsetHeight ?? 0) + state.offset.value;
        },
        /** Opens the closed sheet the way a completed drag up does: it starts
         *  pulled down by its full height, and the layout's --sheet-drag
         *  transition takes it to 0, so the sheet rises from the footer. The
         *  start pose is set without a transition, and the layout is read once so
         *  the browser commits it first. */
        async slideOpen(onOpen: () => void): Promise<void> {
            state.dragging.value = true;
            onOpen();
            await nextTick();
            state.offset.value = sheet.sheetHeight();
            await nextTick();
            options.layoutEl.value?.getBoundingClientRect();
            state.dragging.value = false;
            state.offset.value = 0;
        },
        startDrag(y: number, time: number): void {
            state.dragging.value = true;
            state.startY = y;
            state.lastY = y;
            state.lastT = time;
            state.velocity = 0;
            state.offset.value = 0;
        },
        track(y: number, time: number): void {
            sheet.measure(y, time);
            state.offset.value = Math.min(Math.max(0, y - state.startY), sheet.sheetHeight());
        },
        trackPill(event: PointerEvent): void {
            state.pillUp = state.startY - event.clientY;
            if (!state.pillOpened) {
                if (state.pillUp < PILL_DRAG_PX) {
                    return;
                }
                state.pillOpened = true;
                state.pillDragged = true;
                void sheet.openFromPill();
            }
            sheet.measure(event.clientY, event.timeStamp);
            if (sheet.sheetHeight() > 0) {
                state.offset.value = Math.min(
                    Math.max(0, sheet.sheetHeight() - state.pillUp),
                    sheet.sheetHeight(),
                );
            }
        },
    };

    // Handle and title row: pointer events, captured so the drag keeps
    // following the pointer outside the grab area. Buttons inside the row
    // (the sidebar tabs, the icons, the X) keep their clicks.
    const grab = {
        pointercancel(): void {
            if (state.tracking === 'pointer') {
                sheet.release();
            }
        },
        pointerdown(event: PointerEvent): void {
            if (
                !sheet.active() ||
                (event.target instanceof Element && event.target.closest(CONTROL_SELECTOR))
            ) {
                return;
            }
            state.tracking = 'pointer';
            sheet.startDrag(event.clientY, event.timeStamp);
            (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
        },
        pointermove(event: PointerEvent): void {
            if (state.tracking === 'pointer') {
                sheet.track(event.clientY, event.timeStamp);
            }
        },
        pointerup(): void {
            if (state.tracking === 'pointer') {
                sheet.release();
            }
        },
    };

    const pill = {
        pointercancel(): void {
            pill.pointerup();
        },
        pointerdown(event: PointerEvent): void {
            if (!options.enabled.value || !options.collapsed.value || state.closing) {
                return;
            }
            state.tracking = 'pill';
            state.pillOpened = false;
            state.pillDragged = false;
            state.startY = event.clientY;
            state.lastY = event.clientY;
            state.lastT = event.timeStamp;
            state.velocity = 0;
            (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
        },
        pointermove(event: PointerEvent): void {
            if (state.tracking === 'pill') {
                sheet.trackPill(event);
            }
        },
        pointerup(): void {
            if (state.tracking !== 'pill') {
                return;
            }
            state.tracking = null;
            if (!state.pillOpened) {
                return;
            }
            state.dragging.value = false;
            const open = shouldOpenSheet({
                height: sheet.sheetHeight(),
                offset: state.offset.value,
                velocity: state.velocity,
            });
            if (open) {
                state.offset.value = 0;
            } else {
                sheet.animateClose();
            }
        },
    };

    return { ...sheet, dragging: state.dragging, grab, layoutStyle, pill };
}

export function useBottomSheet(options: BottomSheetOptions) {
    const sheet = createSheet(options);

    watch(
        options.bodyEl,
        (el, prev) => {
            sheet.detach(prev ?? null);
            sheet.attach(el);
        },
        { immediate: true },
    );

    watch(options.collapsed, (collapsed) => {
        if (collapsed) {
            sheet.reset();
        }
    });

    onBeforeUnmount(() => sheet.detach(options.bodyEl.value));

    return {
        close: sheet.close,
        dragging: sheet.dragging,
        grab: sheet.grab,
        layoutStyle: sheet.layoutStyle,
        pill: sheet.pill,
        pillClick: sheet.pillClick,
    };
}

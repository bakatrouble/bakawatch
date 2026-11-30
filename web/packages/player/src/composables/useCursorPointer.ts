// Local side of the shared pointer (`cursor:point`): while the
// activation is held over the picture, the local marker follows the pointer
// and positions are sent, throttled, normalized to the picture rect. Release
// (button up, key up, leaving the picture, blur, tab hidden, disable) sends
// `active: false` so no marker is left behind. Never seeks.

import type { PointerActivation } from '@bakawatch/shared/stores/device-prefs.ts';
import { type ComputedRef, type Ref, onScopeDispose, ref, watch } from 'vue';

import {
    CURSOR_POINT_HEARTBEAT_MS,
    CURSOR_POINT_SEND_INTERVAL_MS,
    type NormalizedPoint,
    type PictureRect,
    toNormalized,
} from '../cursor-point';

// MouseEvent.button values: 1 is the middle button, 2 the secondary (right).
const BUTTON_FOR: Record<'right' | 'middle', number> = { middle: 1, right: 2 };

const TYPING_TAG_PATTERN = /^(?<tag>INPUT|TEXTAREA|SELECT)$/;

// Typing in a field must not start a pointer.
function isTypingTarget(target: EventTarget | null): boolean {
    return (
        target instanceof HTMLElement &&
        (target.isContentEditable || TYPING_TAG_PATTERN.test(target.tagName))
    );
}

interface CursorPointerOptions {
    box: Ref<HTMLElement | null>;
    // Sharing on and the picture is a native video (not the YouTube iframe).
    enabled: ComputedRef<boolean>;
    activation: ComputedRef<PointerActivation>;
    keyCode: ComputedRef<string>;
    // The picture rect in box-local pixels.
    rect: () => PictureRect;
    send: (active: boolean, x?: number, y?: number) => void;
}

export function useCursorPointer(options: CursorPointerOptions) {
    const { box, enabled, activation, keyCode, rect, send } = options;
    // Held: the activation is down. Local: the normalized spot while inside the picture.
    const held = ref(false),
        local = ref<NormalizedPoint | null>(null);
    // Last pointer position in client px (the key activation replays it).
    let lastClient: { x: number; y: number } | null = null,
        lastSent: NormalizedPoint | null = null,
        lastSentAt = 0,
        flushTimer: number | null = null,
        heartbeat: number | null = null;

    const ctl = {
        applyPoint(point: NormalizedPoint | null): void {
            if (point === null) {
                local.value = null;
                ctl.sendClear();
                return;
            }
            local.value = point;
            ctl.sendPosition();
            ctl.startHeartbeat();
        },
        clearTimers(): void {
            if (flushTimer !== null) {
                window.clearTimeout(flushTimer);
                flushTimer = null;
            }
            if (heartbeat !== null) {
                window.clearInterval(heartbeat);
                heartbeat = null;
            }
        },
        detach(el: HTMLElement | null): void {
            el?.removeEventListener('pointerdown', ctl.onPointerDown);
            el?.removeEventListener('pointermove', ctl.onPointerMove);
            el?.removeEventListener('pointerleave', ctl.onPointerLeave);
            el?.removeEventListener('contextmenu', ctl.onContextMenu);
        },
        engage(): void {
            if (held.value) {
                return;
            }
            held.value = true;
            window.addEventListener('pointerup', ctl.onWindowPointerUp);
            window.addEventListener('blur', ctl.release);
            if (lastClient !== null) {
                ctl.track(lastClient.x, lastClient.y);
            }
        },
        flushNow(): void {
            if (flushTimer !== null) {
                window.clearTimeout(flushTimer);
                flushTimer = null;
            }
            const point = local.value;
            if (point === null) {
                return;
            }
            lastSent = point;
            lastSentAt = Date.now();
            send(true, point.x, point.y);
        },
        onContextMenu(event: MouseEvent): void {
            if (enabled.value && activation.value === 'right') {
                event.preventDefault();
            }
        },
        onKeyDown(event: KeyboardEvent): void {
            if (
                activation.value === 'key' &&
                event.code === keyCode.value &&
                !event.repeat &&
                enabled.value &&
                !isTypingTarget(event.target)
            ) {
                window.addEventListener('keyup', ctl.onKeyUp);
                ctl.engage();
            }
        },
        onKeyUp(event: KeyboardEvent): void {
            if (activation.value === 'key' && event.code === keyCode.value) {
                ctl.release();
            }
        },
        onPointerDown(event: PointerEvent): void {
            if (!enabled.value || activation.value === 'key') {
                return;
            }
            if (event.button !== BUTTON_FOR[activation.value]) {
                return;
            }
            // The middle button would autoscroll and the right one would open the menu.
            event.preventDefault();
            ctl.track(event.clientX, event.clientY);
            ctl.engage();
        },
        onPointerLeave(): void {
            lastClient = null;
            if (held.value) {
                local.value = null;
                ctl.sendClear();
            }
        },
        // The right button opens the context menu on release; hold it instead.
        onPointerMove(event: PointerEvent): void {
            ctl.track(event.clientX, event.clientY);
        },
        onVisibility(): void {
            if (document.visibilityState === 'hidden') {
                ctl.release();
            }
        },
        // Listeners live on the box element (attached when it mounts), so the
        // template needs no handlers on a static element.
        onWindowPointerUp(event: PointerEvent): void {
            if (activation.value !== 'key' && event.button === BUTTON_FOR[activation.value]) {
                ctl.release();
            }
        },
        release(): void {
            if (!held.value && local.value === null && lastSent === null) {
                return;
            }
            held.value = false;
            local.value = null;
            ctl.clearTimers();
            ctl.sendClear();
            window.removeEventListener('pointerup', ctl.onWindowPointerUp);
            window.removeEventListener('blur', ctl.release);
            window.removeEventListener('keyup', ctl.onKeyUp);
        },
        scheduleFlush(wait: number): void {
            if (flushTimer === null) {
                flushTimer = window.setTimeout(() => {
                    flushTimer = null;
                    ctl.sendPosition();
                }, wait);
            }
        },
        sendClear(): void {
            if (lastSent !== null) {
                send(false);
                lastSent = null;
            }
        },
        // Send the position now, or at the end of the throttle window.
        sendPosition(): void {
            if (local.value === null) {
                return;
            }
            const wait = CURSOR_POINT_SEND_INTERVAL_MS - (Date.now() - lastSentAt);
            if (wait > 0) {
                ctl.scheduleFlush(wait);
                return;
            }
            ctl.flushNow();
        },
        startHeartbeat(): void {
            if (heartbeat === null) {
                heartbeat = window.setInterval(() => {
                    if (lastSent !== null && local.value !== null) {
                        send(true, local.value.x, local.value.y);
                    }
                }, CURSOR_POINT_HEARTBEAT_MS);
            }
        },
        // Track the pointer inside the box: inside the picture the marker and the
        // throttled sender follow it; outside, the viewer's marker clears.
        track(clientX: number, clientY: number): void {
            const bounds = box.value?.getBoundingClientRect();
            if (!bounds) {
                return;
            }
            lastClient = { x: clientX, y: clientY };
            if (!held.value) {
                return;
            }
            const point = toNormalized(clientX - bounds.left, clientY - bounds.top, rect());
            ctl.applyPoint(point);
        },
    };

    watch(
        box,
        (el, previous) => {
            ctl.detach(previous ?? null);
            el?.addEventListener('pointerdown', ctl.onPointerDown);
            el?.addEventListener('pointermove', ctl.onPointerMove);
            el?.addEventListener('pointerleave', ctl.onPointerLeave);
            el?.addEventListener('contextmenu', ctl.onContextMenu);
        },
        { flush: 'post', immediate: true },
    );

    window.addEventListener('keydown', ctl.onKeyDown);
    document.addEventListener('visibilitychange', ctl.onVisibility);

    // Turning sharing off (or moving to the YouTube iframe) ends an active hold.
    watch(enabled, (next) => {
        if (!next) {
            ctl.release();
        }
    });

    onScopeDispose(() => {
        ctl.release();
        ctl.detach(box.value);
        window.removeEventListener('keydown', ctl.onKeyDown);
        document.removeEventListener('visibilitychange', ctl.onVisibility);
    });

    return { held, local };
}

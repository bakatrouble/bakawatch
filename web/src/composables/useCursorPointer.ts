// Local side of the shared pointer (`cursor:point`, SYNC-270): while the
// activation is held over the picture, the local marker follows the pointer
// and positions are sent, throttled, normalized to the picture rect. Release
// (button up, key up, leaving the picture, blur, tab hidden, disable) sends
// `active: false` so no marker is left behind. Never seeks.

import { type ComputedRef, onScopeDispose, type Ref, ref, watch } from 'vue';
import {
    CURSOR_POINT_HEARTBEAT_MS,
    CURSOR_POINT_SEND_INTERVAL_MS,
    type NormalizedPoint,
    type PictureRect,
    toNormalized,
} from '../player/cursor-point';
import type { PointerActivation } from '../stores/device-prefs';

// MouseEvent.button values: 1 is the middle button, 2 the secondary (right).
const BUTTON_FOR: Record<'right' | 'middle', number> = { right: 2, middle: 1 };

export interface CursorPointerOptions {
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
    const held = ref(false);
    const local = ref<NormalizedPoint | null>(null);
    // Last pointer position in client px (the key activation replays it).
    let lastClient: { x: number; y: number } | null = null;
    let lastSent: NormalizedPoint | null = null;
    let lastSentAt = 0;
    let flushTimer: number | null = null;
    let heartbeat: number | null = null;

    function clearTimers(): void {
        if (flushTimer !== null) {
            window.clearTimeout(flushTimer);
            flushTimer = null;
        }
        if (heartbeat !== null) {
            window.clearInterval(heartbeat);
            heartbeat = null;
        }
    }

    function sendClear(): void {
        if (lastSent !== null) {
            send(false);
            lastSent = null;
        }
    }

    // Send the position now, or at the end of the throttle window.
    function sendPosition(): void {
        if (local.value === null) {
            return;
        }
        const wait = CURSOR_POINT_SEND_INTERVAL_MS - (Date.now() - lastSentAt);
        if (wait > 0) {
            if (flushTimer === null) {
                flushTimer = window.setTimeout(() => {
                    flushTimer = null;
                    sendPosition();
                }, wait);
            }
            return;
        }
        if (flushTimer !== null) {
            window.clearTimeout(flushTimer);
            flushTimer = null;
        }
        const point = local.value;
        lastSent = point;
        lastSentAt = Date.now();
        send(true, point.x, point.y);
    }

    function startHeartbeat(): void {
        if (heartbeat === null) {
            heartbeat = window.setInterval(() => {
                if (lastSent !== null && local.value !== null) {
                    send(true, local.value.x, local.value.y);
                }
            }, CURSOR_POINT_HEARTBEAT_MS);
        }
    }

    // Track the pointer inside the box: inside the picture the marker and the
    // throttled sender follow it; outside, the viewer's marker clears.
    function track(clientX: number, clientY: number): void {
        const bounds = box.value?.getBoundingClientRect();
        if (!bounds) {
            return;
        }
        lastClient = { x: clientX, y: clientY };
        if (!held.value) {
            return;
        }
        const point = toNormalized(clientX - bounds.left, clientY - bounds.top, rect());
        if (point === null) {
            local.value = null;
            sendClear();
            return;
        }
        local.value = point;
        sendPosition();
        startHeartbeat();
    }

    function release(): void {
        if (!held.value && local.value === null && lastSent === null) {
            return;
        }
        held.value = false;
        local.value = null;
        clearTimers();
        sendClear();
        window.removeEventListener('pointerup', onWindowPointerUp);
        window.removeEventListener('blur', release);
        window.removeEventListener('keyup', onKeyUp);
    }

    function engage(): void {
        if (held.value) {
            return;
        }
        held.value = true;
        window.addEventListener('pointerup', onWindowPointerUp);
        window.addEventListener('blur', release);
        if (lastClient !== null) {
            track(lastClient.x, lastClient.y);
        }
    }

    function onWindowPointerUp(event: PointerEvent): void {
        if (activation.value !== 'key' && event.button === BUTTON_FOR[activation.value]) {
            release();
        }
    }

    function onKeyUp(event: KeyboardEvent): void {
        if (activation.value === 'key' && event.code === keyCode.value) {
            release();
        }
    }

    function onKeyDown(event: KeyboardEvent): void {
        if (
            activation.value === 'key' &&
            event.code === keyCode.value &&
            !event.repeat &&
            enabled.value &&
            !isTypingTarget(event.target)
        ) {
            window.addEventListener('keyup', onKeyUp);
            engage();
        }
    }

    // Typing in a field must not start a pointer.
    function isTypingTarget(target: EventTarget | null): boolean {
        return (
            target instanceof HTMLElement &&
            (target.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName))
        );
    }

    function onPointerDown(event: PointerEvent): void {
        if (!enabled.value || activation.value === 'key') {
            return;
        }
        if (event.button !== BUTTON_FOR[activation.value]) {
            return;
        }
        // The middle button would autoscroll and the right one would open the menu.
        event.preventDefault();
        track(event.clientX, event.clientY);
        engage();
    }

    function onPointerMove(event: PointerEvent): void {
        track(event.clientX, event.clientY);
    }

    function onPointerLeave(): void {
        lastClient = null;
        if (held.value) {
            local.value = null;
            sendClear();
        }
    }

    // The right button opens the context menu on release; hold it instead.
    function onContextMenu(event: MouseEvent): void {
        if (enabled.value && activation.value === 'right') {
            event.preventDefault();
        }
    }

    function onVisibility(): void {
        if (document.visibilityState === 'hidden') {
            release();
        }
    }

    // Listeners live on the box element (attached when it mounts), so the
    // template needs no handlers on a static element.
    function detach(el: HTMLElement | null): void {
        el?.removeEventListener('pointerdown', onPointerDown);
        el?.removeEventListener('pointermove', onPointerMove);
        el?.removeEventListener('pointerleave', onPointerLeave);
        el?.removeEventListener('contextmenu', onContextMenu);
    }

    watch(
        box,
        (el, previous) => {
            detach(previous ?? null);
            el?.addEventListener('pointerdown', onPointerDown);
            el?.addEventListener('pointermove', onPointerMove);
            el?.addEventListener('pointerleave', onPointerLeave);
            el?.addEventListener('contextmenu', onContextMenu);
        },
        { immediate: true, flush: 'post' },
    );

    window.addEventListener('keydown', onKeyDown);
    document.addEventListener('visibilitychange', onVisibility);

    // Turning sharing off (or moving to the YouTube iframe) ends an active hold.
    watch(enabled, (next) => {
        if (!next) {
            release();
        }
    });

    onScopeDispose(() => {
        release();
        detach(box.value);
        window.removeEventListener('keydown', onKeyDown);
        document.removeEventListener('visibilitychange', onVisibility);
    });

    return { held, local };
}

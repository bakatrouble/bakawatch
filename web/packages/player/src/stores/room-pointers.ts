// Other viewers' shared pointers (`cursor:point`) from room:control. Kept
// apart from the room store: the store feeds `set` with each control frame,
// and the view list re-evaluates on a short tick while any pointer is alive,
// so a pointer fades out at its TTL even when no new frame arrives.

import { type Ref, computed, onScopeDispose, ref } from 'vue';

import { type RemotePointer, pointerOpacity, toRemotePointers } from '../cursor-point';
import { serverNowEstimateMs } from '../server-clock';

const POINTER_TICK_MS = 250;

// A raw pointer as the strip draws it, faded on the server clock.
function toRemoteView(
    pointer: RemotePointer,
    now: number,
    names: Map<string, string>,
): RemotePointerView {
    return {
        ...pointer,
        name: names.get(pointer.userId) || pointer.userId || 'Someone',
        opacity: pointerOpacity(pointer.updatedAt, now),
    };
}

export interface RemotePointerView extends RemotePointer {
    name: string;
    opacity: number;
}

export function useRemotePointers(selfUid: Ref<string | null>, names: Ref<Map<string, string>>) {
    const raw = ref<RemotePointer[]>([]);
    const tick = ref(0);
    let timer: number | null = null;

    function stopTimer(): void {
        if (timer !== null) {
            window.clearInterval(timer);
            timer = null;
        }
    }

    function startTimer(): void {
        if (timer === null) {
            timer = window.setInterval(() => {
                tick.value += 1;
                // Every pointer has faded out: stop until the next frame.
                const now = serverNowEstimateMs();
                if (raw.value.every((pointer) => pointerOpacity(pointer.updatedAt, now) <= 0)) {
                    stopTimer();
                }
            }, POINTER_TICK_MS);
        }
    }

    // Replace the set with a control frame's `pointers` (absent means none).
    function set(frame: unknown): void {
        raw.value = toRemotePointers(frame);
        if (raw.value.length > 0) {
            startTimer();
        } else {
            stopTimer();
        }
    }

    function clear(): void {
        set(undefined);
    }

    // Other viewers only (our own marker is drawn from the local pointer), with
    // the TTL fade applied on the server clock.
    const views = computed<RemotePointerView[]>(() => {
        // Read the tick so the list re-evaluates while the clock moves on.
        void tick.value;
        const now = serverNowEstimateMs();
        return raw.value
            .filter((pointer) => pointer.userId !== selfUid.value)
            .map((pointer) => toRemoteView(pointer, now, names.value))
            .filter((view) => view.opacity > 0);
    });

    onScopeDispose(stopTimer);

    return { clear, set, views };
}

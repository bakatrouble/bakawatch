// Other viewers' shared pointers (`cursor:point`) from room:control. Kept
// apart from the room store: the store feeds `set` with each control frame,
// and the view list re-evaluates on a short tick while any pointer is alive,
// so a pointer fades out at its TTL even when no new frame arrives.

import { computed, onScopeDispose, type Ref, ref } from 'vue';
import { pointerOpacity, type RemotePointer, toRemotePointers } from '../player/cursor-point';
import { serverNowEstimateMs } from '../player/server-clock';

const POINTER_TICK_MS = 250;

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
                if (raw.value.every((p) => pointerOpacity(p.updatedAt, now) <= 0)) {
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
        const out: RemotePointerView[] = [];
        for (const pointer of raw.value) {
            if (pointer.userId === selfUid.value) {
                continue;
            }
            const opacity = pointerOpacity(pointer.updatedAt, now);
            if (opacity <= 0) {
                continue;
            }
            out.push({
                ...pointer,
                name: names.value.get(pointer.userId) || pointer.userId || 'Someone',
                opacity,
            });
        }
        return out;
    });

    onScopeDispose(stopTimer);

    return { set, clear, views };
}

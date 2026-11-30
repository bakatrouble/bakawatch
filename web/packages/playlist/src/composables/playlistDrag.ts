// Playlist rows: YouTube thumbnails, the pinned current item, and pointer-driven
// reorder. The dragged row follows the pointer on a vertical rail; the other rows
// slide (FLIP) to make space. On release one REST move request
// (`POST .../items/{itemId}/move`) is sent, computed
// from the order at drag start and the final order.

import { extractYouTubeVideoId } from '@bakawatch/player/youtube.ts';
import { useEventListener } from '@vueuse/core';
import { type ComputedRef, computed, nextTick, type Ref, ref, watch } from 'vue';

// YouTube thumbnails come from the video id; other sources get no thumbnail.
function thumbnailFor(sourceUrl: string | null | undefined): string | null {
    const id = sourceUrl ? extractYouTubeVideoId(sourceUrl) : null;
    return id === null ? null : `https://i.ytimg.com/vi/${id}/mqdefault.jpg`;
}

// One playlist row's thumbnail: the server frame wins when the item has
// one, YouTube falls back to the video-id image, anything else gets the
// placeholder (null).
interface ThumbnailItem {
    thumbnailUrl?: string | null;
    sourceUrl?: string | null;
}

export function thumbnailForItem(item: ThumbnailItem | null | undefined): string | null {
    const server =
        typeof item?.thumbnailUrl === 'string' && item.thumbnailUrl.trim() !== ''
            ? item.thumbnailUrl
            : null;
    if (server !== null) {
        return server;
    }
    return thumbnailFor(item?.sourceUrl);
}

interface PlaylistRow<T> {
    item: T;
    index: number;
}

interface DragOptions<T extends { id: string }> {
    canMutate: () => boolean;
    items: () => T[];
    moveItem: (itemId: string, to: number) => Promise<boolean>;
}

const DRAG_THRESHOLD_PX = 4;
const SLIDE_MS = 200;
const INTERACTIVE = 'button, a, input, textarea, select';

export function usePlaylistDrag<T extends { id: string }>(
    options: DragOptions<T>,
): {
    rows: ComputedRef<PlaylistRow<T>[]>;
    dragId: Ref<string | null>;
    canDrag: (index: number) => boolean;
    bindRow: (id: string, el: unknown) => void;
    onPointerDown: (event: PointerEvent, id: string, index: number) => void;
} {
    const dragId = ref<string | null>(null);
    // Displayed server order while dragging or until the server confirms a move.
    const dragOrder = ref<string[] | null>(null);
    const rowEls = new Map<string, HTMLElement>();
    let startOrder: string[] = [];
    let pending: { id: string; startY: number } | null = null;
    let dragEl: HTMLElement | null = null;
    let startOffsetTop = 0;
    let startClientY = 0;
    let lastClientY = 0;

    function bindRow(id: string, el: unknown): void {
        if (el instanceof HTMLElement) {
            rowEls.set(id, el);
        } else {
            rowEls.delete(id);
        }
    }

    function snapshotIds(): string[] {
        return options.items().map((item) => item.id);
    }

    function pinnedId(): string | null {
        return options.items()[0]?.id ?? null;
    }

    // Current item first; the rest in the displayed order.
    const rows = computed<PlaylistRow<T>[]>(() => {
        const all = options.items();
        const byId = new Map(all.map((item, index) => [item.id, { item, index }]));
        const order = dragOrder.value ?? snapshotIds();
        const pinned = pinnedId();
        const ordered = order.flatMap((id) => {
            const row = byId.get(id);
            return row ? [row] : [];
        });
        return [
            ...ordered.filter((row) => row.item.id === pinned),
            ...ordered.filter((row) => row.item.id !== pinned),
        ];
    });

    // Drop the optimistic order once the server snapshot changes.
    watch(
        () => snapshotIds().join('\n'),
        () => {
            if (dragId.value === null) {
                dragOrder.value = null;
            }
        },
    );

    function canDrag(index: number): boolean {
        // The head is the current item and cannot be dragged away.
        return options.canMutate() && index !== 0;
    }

    function onPointerDown(event: PointerEvent, id: string, index: number): void {
        if (!canDrag(index) || event.button !== 0 || dragId.value !== null) {
            return;
        }
        const target = event.target as HTMLElement | null;
        if (target?.closest(INTERACTIVE)) {
            return;
        }
        pending = { id, startY: event.clientY };
    }

    function onPointerMove(event: PointerEvent): void {
        if (pending === null) {
            return;
        }
        if (dragId.value === null) {
            if (Math.abs(event.clientY - pending.startY) < DRAG_THRESHOLD_PX) {
                return;
            }
            beginDrag(pending.id, pending.startY);
        }
        lastClientY = event.clientY;
        placeDragged(event.clientY);
        retarget();
    }

    function beginDrag(id: string, startY: number): void {
        const el = rowEls.get(id);
        if (!el) {
            pending = null;
            return;
        }
        const base = dragOrder.value ?? snapshotIds();
        startOrder = base.slice();
        dragOrder.value = base.slice();
        dragId.value = id;
        dragEl = el;
        startOffsetTop = el.offsetTop;
        startClientY = startY;
        lastClientY = startY;
        el.style.transition = 'none';
        el.style.zIndex = '20';
        document.body.style.userSelect = 'none';
    }

    // Keep the dragged row under the pointer, on the vertical rail. The layout
    // shift caused by reorders is subtracted so it does not jump.
    // Keep the dragged row inside the list: from the top of the first
    // draggable row to the bottom of the last row. A transform past that
    // edge would extend the scroll area and show a scrollbar.
    function placeDragged(clientY: number): void {
        const el = dragEl;
        if (el === null) {
            return;
        }
        const pinned = pinnedId();
        let top = Number.POSITIVE_INFINITY;
        let bottom = Number.NEGATIVE_INFINITY;
        for (const [rowId, row] of rowEls) {
            if (rowId === pinned) {
                continue;
            }
            top = Math.min(top, row.offsetTop);
            bottom = Math.max(bottom, row.offsetTop + row.offsetHeight);
        }
        const wanted = startOffsetTop + (clientY - startClientY);
        const maxTop = Math.max(top, bottom - el.offsetHeight);
        const clamped = Math.min(Math.max(wanted, top), maxTop);
        el.style.transform = `translateY(${clamped - el.offsetTop}px)`;
    }

    // Insertion index among the queued rows from the dragged row's centre. A row changes sides
    // when the dragged row's centre crosses the boundary between the two rows: the row's edge
    // facing the dragged row. That is the middle of the two rows (half of the dragged row is over
    // the neighbour) in both directions.
    function retarget(): void {
        const id = dragId.value;
        const el = dragEl;
        if (id === null || el === null) {
            return;
        }
        const centre = startOffsetTop + (lastClientY - startClientY) + el.offsetHeight / 2;
        const queued = rows.value
            .map((row) => row.item.id)
            .filter((rowId) => rowId === id || rowEls.has(rowId));
        const current = queued.indexOf(id);
        const others = queued.filter((rowId) => rowId !== id);
        const desired = others.filter((rowId) => {
            const other = rowEls.get(rowId);
            if (other === undefined) {
                return false;
            }
            const top = other.offsetTop;
            const bottom = top + other.offsetHeight;
            // Above the dragged row: it stays before until the centre rises past its bottom edge.
            // Below it: it moves before once the centre drops past its top edge.
            const above = queued.indexOf(rowId) < current;
            return above ? centre > bottom : centre > top;
        }).length;
        if (desired !== current) {
            reorderTo(id, others, desired);
        }
    }

    function reorderTo(id: string, others: string[], desired: number): void {
        const before = new Map<string, number>();
        for (const [rowId, el] of rowEls) {
            before.set(rowId, el.getBoundingClientRect().top);
        }
        const next = (dragOrder.value ?? snapshotIds()).filter((rowId) => rowId !== id);
        const anchor = desired < others.length ? others[desired] : null;
        const at = anchor === null ? next.length : next.indexOf(anchor);
        next.splice(at, 0, id);
        dragOrder.value = next;
        nextTick().then(() => {
            slideOthers(before, id);
            placeDragged(lastClientY);
        });
    }

    // FLIP: start each other row at its old visual top and ease it to the new one.
    function slideOthers(before: Map<string, number>, id: string): void {
        for (const [rowId, el] of rowEls) {
            const oldTop = before.get(rowId);
            if (rowId === id || oldTop === undefined) {
                continue;
            }
            el.style.transition = 'none';
            el.style.transform = '';
            const layoutTop = el.getBoundingClientRect().top;
            const delta = oldTop - layoutTop;
            if (delta === 0) {
                continue;
            }
            el.style.transform = `translateY(${delta}px)`;
            void el.offsetHeight;
            el.style.transition = `transform ${SLIDE_MS}ms ease`;
            el.style.transform = '';
        }
    }

    function onPointerUp(): void {
        const id = dragId.value;
        const el = dragEl;
        pending = null;
        if (id === null) {
            return;
        }
        const finalOrder = dragOrder.value ?? startOrder;
        dragId.value = null;
        dragEl = null;
        document.body.style.userSelect = '';
        if (el) {
            el.style.zIndex = '';
            el.style.transition = `transform ${SLIDE_MS}ms ease`;
            el.style.transform = '';
            el.addEventListener(
                'transitionend',
                () => {
                    el.style.transition = '';
                },
                { once: true },
            );
        }
        const from = startOrder.indexOf(id);
        const to = finalOrder.indexOf(id);
        if (from !== -1 && to !== -1 && from !== to) {
            void options.moveItem(id, to);
        } else {
            dragOrder.value = null;
        }
    }

    // Registered for the component's lifetime; the pending/dragId guards
    // make idle pointer traffic a no-op, matching the previous
    // add-on-drag-start and remove-on-release behaviour.
    useEventListener(window, 'pointermove', onPointerMove);
    useEventListener(window, ['pointerup', 'pointercancel'], onPointerUp);

    return { rows, dragId, canDrag, bindRow, onPointerDown };
}

// Playlist rows: YouTube thumbnails, the pinned current item, and pointer-driven
// reorder. The dragged row follows the pointer on a vertical rail; the other rows
// slide (FLIP) to make space. On release one REST move request
// (`POST .../items/{itemId}/move`) is sent, computed
// from the order at drag start and the final order.

import { extractYouTubeVideoId } from '@bakawatch/player/youtube.ts';
import { useEventListener } from '@vueuse/core';
import { type ComputedRef, type Ref, computed, nextTick, ref, watch } from 'vue';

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

interface DragState<T extends { id: string }> {
    options: DragOptions<T>;
    dragId: Ref<string | null>;
    dragOrder: Ref<string[] | null>;
    rowEls: Map<string, HTMLElement>;
    startOrder: string[];
    pending: { id: string; startY: number } | null;
    dragEl: HTMLElement | null;
    startOffsetTop: number;
    startClientY: number;
    lastClientY: number;
}

const DRAG_THRESHOLD_PX = 4;
const SLIDE_MS = 200;
const INTERACTIVE = 'button, a, input, textarea, select';

function snapshotIds<T extends { id: string }>(options: DragOptions<T>): string[] {
    return options.items().map((item) => item.id);
}

// Current item first; the rest in the displayed order.
function rowsOf<T extends { id: string }>(
    options: DragOptions<T>,
    dragOrder: string[] | null,
): PlaylistRow<T>[] {
    const all = options.items();
    const byId = new Map(all.map((item, index) => [item.id, { index, item }]));
    const pinned = all[0]?.id ?? null;
    const ordered = (dragOrder ?? snapshotIds(options)).flatMap((id) => {
        const row = byId.get(id);
        return row ? [row] : [];
    });
    return [
        ...ordered.filter((row) => row.item.id === pinned),
        ...ordered.filter((row) => row.item.id !== pinned),
    ];
}

function bindRow<T extends { id: string }>(state: DragState<T>, id: string, el: unknown): void {
    if (el instanceof HTMLElement) {
        state.rowEls.set(id, el);
    } else {
        state.rowEls.delete(id);
    }
}

function canDrag<T extends { id: string }>(state: DragState<T>, index: number): boolean {
    // The head is the current item and cannot be dragged away.
    return state.options.canMutate() && index !== 0;
}

function onPointerDown<T extends { id: string }>(
    state: DragState<T>,
    payload: { event: PointerEvent; id: string; index: number },
): void {
    const { event, id, index } = payload;
    if (!canDrag(state, index) || event.button !== 0 || state.dragId.value !== null) {
        return;
    }
    const target = event.target as HTMLElement | null;
    if (target?.closest(INTERACTIVE)) {
        return;
    }
    state.pending = { id, startY: event.clientY };
}

function onPointerMove<T extends { id: string }>(state: DragState<T>, event: PointerEvent): void {
    const { pending } = state;
    if (pending === null) {
        return;
    }
    if (state.dragId.value === null) {
        if (Math.abs(event.clientY - pending.startY) < DRAG_THRESHOLD_PX) {
            return;
        }
        beginDrag(state, pending.id, pending.startY);
    }
    state.lastClientY = event.clientY;
    placeDragged(state, event.clientY);
    retarget(state);
}

function beginDrag<T extends { id: string }>(
    state: DragState<T>,
    id: string,
    startY: number,
): void {
    const el = state.rowEls.get(id);
    if (!el) {
        state.pending = null;
        return;
    }
    const base = state.dragOrder.value ?? snapshotIds(state.options);
    markDragging(state, { base, el, id, startY });
}

function markDragging<T extends { id: string }>(
    state: DragState<T>,
    payload: { base: string[]; el: HTMLElement; id: string; startY: number },
): void {
    const { base, el, id, startY } = payload;
    state.startOrder = [...base];
    state.dragOrder.value = [...base];
    state.dragId.value = id;
    state.dragEl = el;
    state.startOffsetTop = el.offsetTop;
    state.startClientY = startY;
    state.lastClientY = startY;
    styleDragged(el);
}

function styleDragged(el: HTMLElement): void {
    el.style.transition = 'none';
    el.style.zIndex = '20';
    document.body.style.userSelect = 'none';
}

// Keep the dragged row under the pointer, on the vertical rail. The layout
// shift caused by reorders is subtracted so it does not jump.
// Keep the dragged row inside the list: from the top of the first
// draggable row to the bottom of the last row. A transform past that
// edge would extend the scroll area and show a scrollbar.
function placeDragged<T extends { id: string }>(state: DragState<T>, clientY: number): void {
    const el = state.dragEl;
    if (el === null) {
        return;
    }
    const { maxTop, top } = railBounds(state, el.offsetHeight);
    const wanted = state.startOffsetTop + (clientY - state.startClientY);
    const clamped = Math.min(Math.max(wanted, top), maxTop);
    el.style.transform = `translateY(${clamped - el.offsetTop}px)`;
}

function railBounds<T extends { id: string }>(
    state: DragState<T>,
    height: number,
): { maxTop: number; top: number } {
    const pinned = state.options.items()[0]?.id ?? null;
    let top = Number.POSITIVE_INFINITY;
    let bottom = Number.NEGATIVE_INFINITY;
    for (const [rowId, row] of state.rowEls) {
        if (rowId !== pinned) {
            top = Math.min(top, row.offsetTop);
            bottom = Math.max(bottom, row.offsetTop + row.offsetHeight);
        }
    }
    return { maxTop: Math.max(top, bottom - height), top };
}

// Insertion index among the queued rows from the dragged row's centre. A row changes sides
// when the dragged row's centre crosses the boundary between the two rows: the row's edge
// facing the dragged row. That is the middle of the two rows (half of the dragged row is over
// the neighbour) in both directions.
function retarget<T extends { id: string }>(state: DragState<T>): void {
    const id = state.dragId.value;
    const el = state.dragEl;
    if (id === null || el === null) {
        return;
    }
    const target = targetFor(state, id, el);
    if (target.desired !== target.current) {
        reorderTo(state, { desired: target.desired, id, others: target.others });
    }
}

function targetFor<T extends { id: string }>(
    state: DragState<T>,
    id: string,
    el: HTMLElement,
): { current: number; desired: number; others: string[] } {
    const centre =
        state.startOffsetTop + (state.lastClientY - state.startClientY) + el.offsetHeight / 2;
    const queued = rowsOf(state.options, state.dragOrder.value)
        .map((row) => row.item.id)
        .filter((rowId) => rowId === id || state.rowEls.has(rowId));
    const current = queued.indexOf(id);
    const others = queued.filter((rowId) => rowId !== id);
    const desired = desiredCount(state, { centre, current, others, queued });
    return { current, desired, others };
}

// Vertical extent of a row, in the list's own coordinates.
export interface RowSpan {
    bottom: number;
    top: number;
}

// How many of the other queued rows should sit before the dragged row, given its centre line.
// A row above the dragged one stays before it until the centre rises past the row's bottom
// edge; a row below it moves before once the centre drops past the row's top edge.
export function countBefore(payload: {
    centre: number;
    current: number;
    others: string[];
    queued: string[];
    spans: ReadonlyMap<string, RowSpan>;
}): number {
    const { centre, current, others, queued, spans } = payload;
    return others.filter((rowId) => {
        const span = spans.get(rowId);
        if (span === undefined) {
            return false;
        }
        const above = queued.indexOf(rowId) < current;
        return above ? centre > span.bottom : centre > span.top;
    }).length;
}

// The order with `id` moved so that `desired` of the other rows come before it.
export function orderWithMove(
    order: readonly string[],
    id: string,
    others: readonly string[],
    desired: number,
): string[] {
    const next = order.filter((rowId) => rowId !== id);
    const anchor = desired < others.length ? others[desired] : null;
    const at = anchor === null ? next.length : next.indexOf(anchor);
    next.splice(at, 0, id);
    return next;
}

function desiredCount<T extends { id: string }>(
    state: DragState<T>,
    payload: { centre: number; current: number; others: string[]; queued: string[] },
): number {
    const spans = new Map<string, RowSpan>();
    for (const [rowId, el] of state.rowEls) {
        spans.set(rowId, { bottom: el.offsetTop + el.offsetHeight, top: el.offsetTop });
    }
    return countBefore({ ...payload, spans });
}

function reorderTo<T extends { id: string }>(
    state: DragState<T>,
    payload: { desired: number; id: string; others: string[] },
): void {
    const { desired, id, others } = payload;
    const before = new Map<string, number>();
    for (const [rowId, el] of state.rowEls) {
        before.set(rowId, el.getBoundingClientRect().top);
    }
    const base = state.dragOrder.value ?? snapshotIds(state.options);
    state.dragOrder.value = orderWithMove(base, id, others, desired);
    afterReorder(state, before, id);
}

function afterReorder<T extends { id: string }>(
    state: DragState<T>,
    before: Map<string, number>,
    id: string,
): void {
    nextTick().then(() => {
        slideOthers(state, before, id);
        placeDragged(state, state.lastClientY);
    });
}

// FLIP: start each other row at its old visual top and ease it to the new one.
function slideOthers<T extends { id: string }>(
    state: DragState<T>,
    before: Map<string, number>,
    id: string,
): void {
    for (const [rowId, el] of state.rowEls) {
        const oldTop = before.get(rowId);
        if (rowId !== id && oldTop !== undefined) {
            slideRow(el, oldTop);
        }
    }
}

function slideRow(el: HTMLElement, oldTop: number): void {
    el.style.transition = 'none';
    el.style.transform = '';
    const layoutTop = el.getBoundingClientRect().top;
    const delta = oldTop - layoutTop;
    if (delta !== 0) {
        el.style.transform = `translateY(${delta}px)`;
        void el.offsetHeight;
        el.style.transition = `transform ${SLIDE_MS}ms ease`;
        el.style.transform = '';
    }
}

function onPointerUp<T extends { id: string }>(state: DragState<T>): void {
    const id = state.dragId.value;
    const el = state.dragEl;
    state.pending = null;
    if (id !== null) {
        commitDrag(state, id, el);
    }
}

function commitDrag<T extends { id: string }>(
    state: DragState<T>,
    id: string,
    el: HTMLElement | null,
): void {
    const finalOrder = state.dragOrder.value ?? state.startOrder;
    state.dragId.value = null;
    state.dragEl = null;
    document.body.style.userSelect = '';
    releaseStyles(el);
    void commitMove(state, id, finalOrder);
}

// The row eases back to its slot, then the inline transition is cleared. A timer, not
// transitionend: the event does not fire when the transform did not change.
function releaseStyles(el: HTMLElement | null): void {
    if (el) {
        el.style.zIndex = '';
        el.style.transition = `transform ${SLIDE_MS}ms ease`;
        el.style.transform = '';
        setTimeout(() => {
            el.style.transition = '';
        }, SLIDE_MS);
    }
}

// The dropped order stays on screen until the server snapshot shows it; a
// refused move drops it at once, so the list shows the server's order again.
async function commitMove<T extends { id: string }>(
    state: DragState<T>,
    id: string,
    finalOrder: string[],
): Promise<void> {
    const from = state.startOrder.indexOf(id);
    const to = finalOrder.indexOf(id);
    const moved =
        from !== -1 && to !== -1 && from !== to ? await state.options.moveItem(id, to) : false;
    if (!moved) {
        state.dragOrder.value = null;
    }
}

function createDragState<T extends { id: string }>(options: DragOptions<T>): DragState<T> {
    const state: DragState<T> = {
        dragEl: null,
        dragId: ref<string | null>(null),
        dragOrder: ref<string[] | null>(null),
        lastClientY: 0,
        options,
        pending: null,
        rowEls: new Map<string, HTMLElement>(),
        startClientY: 0,
        startOffsetTop: 0,
        startOrder: [],
    };
    // Drop the optimistic order once the server snapshot changes.
    watch(
        () => snapshotIds(options).join('\n'),
        () => {
            if (state.dragId.value === null) {
                state.dragOrder.value = null;
            }
        },
    );
    // Registered for the component's lifetime; the pending/dragId guards
    // make idle pointer traffic a no-op, matching the previous
    // add-on-drag-start and remove-on-release behaviour.
    useEventListener(window, 'pointermove', (event) => onPointerMove(state, event));
    useEventListener(window, ['pointerup', 'pointercancel'], () => onPointerUp(state));
    return state;
}

export function usePlaylistDrag<T extends { id: string }>(
    options: DragOptions<T>,
): {
    rows: ComputedRef<PlaylistRow<T>[]>;
    dragId: Ref<string | null>;
    canDrag: (index: number) => boolean;
    bindRow: (id: string, el: unknown) => void;
    onPointerDown: (event: PointerEvent, id: string, index: number) => void;
} {
    const state = createDragState(options);
    const rows = computed(() => rowsOf(options, state.dragOrder.value));
    return {
        bindRow: (id, el) => bindRow(state, id, el),
        canDrag: (index) => canDrag(state, index),
        dragId: state.dragId,
        onPointerDown: (event, id, index) => onPointerDown(state, { event, id, index }),
        rows,
    };
}

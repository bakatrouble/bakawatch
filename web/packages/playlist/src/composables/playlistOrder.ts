// The reorder maths of a playlist drag: which row the pointer is over, and the order that
// results. Pure, so the tests run without a DOM.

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

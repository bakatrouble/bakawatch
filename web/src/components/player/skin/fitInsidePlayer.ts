// Keeps a floating element (tooltip, settings popup) inside the player container. A centred
// element sits at the middle of its anchor (its offsetParent); if it would cross the player
// edge, it is shifted horizontally by the overshoot. The 12px margin matches the packaged
// positioner's boundary offset (--media-popover-boundary-offset).
// Layout values are used (offsetLeft/offsetWidth), not transformed rects, so an element in the
// middle of its scale/fade transition is placed exactly as it will be when the transition ends.
export const BOUNDARY_PAD = 12;

export function fitInsidePlayer(el: HTMLElement, centred: boolean): void {
    const bounds = el.closest<HTMLElement>('.video-skin');
    const anchor = el.offsetParent as HTMLElement | null;
    if (!bounds || !anchor) {
        return;
    }
    const width = el.offsetWidth;
    const c = bounds.getBoundingClientRect();
    const a = anchor.getBoundingClientRect();
    // Untransformed left edge of the element: anchor position plus the layout offset.
    const layoutLeft = a.left + el.offsetLeft;
    const base = centred ? -width / 2 : 0;
    const left = layoutLeft + base;
    let dx = 0;
    if (left < c.left + BOUNDARY_PAD) {
        dx = c.left + BOUNDARY_PAD - left;
    } else if (left + width > c.right - BOUNDARY_PAD) {
        dx = c.right - BOUNDARY_PAD - (left + width);
    }
    const tx = base + dx;
    el.style.transform = tx === 0 ? '' : `translateX(${tx}px)`;
}

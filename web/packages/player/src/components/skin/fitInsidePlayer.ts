// Keeps a floating element (tooltip, settings popup) inside the player container. A centred
// element sits at the middle of its anchor (its offsetParent); if it would cross the player
// edge, it is shifted horizontally by the overshoot. The 12px margin matches the packaged
// positioner's boundary offset (--media-popover-boundary-offset).
//
// The offset is written to the individual `translate` property, not `transform`. The centring
// part is `-50%` of the element's own width, which the browser resolves every frame, so the
// element stays centred while its width animates (auto-animate on the settings popover). Only
// the edge shift is written from here, and `transform` stays free for other animations.
const BOUNDARY_PAD = 12;

function layoutLeft(el: HTMLElement, anchorRect: DOMRect, base: number): number {
    return anchorRect.left + el.offsetLeft + base;
}

function overflowShift(left: number, width: number, boundsRect: DOMRect): number {
    if (left < boundsRect.left + BOUNDARY_PAD) {
        return boundsRect.left + BOUNDARY_PAD - left;
    }
    if (left + width > boundsRect.right - BOUNDARY_PAD) {
        return boundsRect.right - BOUNDARY_PAD - (left + width);
    }
    return 0;
}

function applyTranslate(el: HTMLElement, shift: number, centred: boolean): void {
    const origin = centred ? '-50%' : '0px';
    el.style.translate = shift === 0 && !centred ? '' : `calc(${origin} + ${shift}px) 0`;
}

export function fitInsidePlayer(el: HTMLElement, centred: boolean): void {
    const bounds = el.closest<HTMLElement>('.video-skin');
    const anchor = el.offsetParent as HTMLElement | null;
    if (!bounds || !anchor) {
        return;
    }
    const width = el.offsetWidth;
    const boundsRect = bounds.getBoundingClientRect();
    // Untransformed left edge of the element: anchor position plus the layout offset.
    const base = centred ? -width / 2 : 0;
    const left = layoutLeft(el, anchor.getBoundingClientRect(), base);
    const shift = overflowShift(left, width, boundsRect);
    applyTranslate(el, shift, centred);
}

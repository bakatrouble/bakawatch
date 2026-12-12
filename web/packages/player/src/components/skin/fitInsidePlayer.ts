// Keeps a floating element (tooltip, settings popup) inside the player container. A centred
// element sits at the middle of its anchor (its offsetParent); if it would cross the player
// edge, it is shifted horizontally by the overshoot. The 12px margin matches the packaged
// positioner's boundary offset (--media-popover-boundary-offset).
//
// The offset is written to the individual `translate` property, not `transform`. The centring
// part is `-50%` of the element's own width, which the browser resolves every frame, so the
// element stays centred while its width animates (auto-animate on the settings popover). Only
// the edge shift is written from here, and `transform` stays free for other animations.
//
// Rects are visual pixels; style offsets are layout pixels. In fullscreen the controls are
// zoomed (CSS `zoom` on .video-controls), so the overshoot is converted by the zoom factor.
const BOUNDARY_PAD = 12;

/** The CSS zoom in effect at `el`: the product of its own and its ancestors' zoom. */
export function layoutZoom(el: HTMLElement): number {
    let zoom = 1;
    for (let node: HTMLElement | null = el; node; node = node.parentElement) {
        const value = parseFloat(getComputedStyle(node).zoom);
        if (Number.isFinite(value) && value > 0) {
            zoom *= value;
        }
    }
    return zoom;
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
    // Measure the untransformed box: clear the shift set on the last pass first.
    el.style.translate = '';
    const box = el.getBoundingClientRect();
    const boundsRect = bounds.getBoundingClientRect();
    // A centred element is pulled left by half its own width.
    const left = centred ? box.left - box.width / 2 : box.left;
    const shift = overflowShift(left, box.width, boundsRect);
    applyTranslate(el, shift / layoutZoom(el), centred);
}

// Snap decisions for the bottom sheet after a release: close a pulled-down sheet, or open a
// closed one dragged up from its pill. Pure, so the thresholds are tested without a DOM.

// Release past this share of the sheet's height closes it.
const SHEET_CLOSE_FRACTION = 0.4;
// A downward release faster than this (px per ms) closes it whatever the distance.
const SHEET_FLICK_PX_PER_MS = 0.5;

export interface SheetRelease {
    /** How far the sheet is pulled down from its open position, in px. */
    offset: number;
    /** The sheet's height, in px. */
    height: number;
    /** The last move's speed, in px per ms; positive is downward. */
    velocity: number;
}

/** Snap decision: close when dragged far enough down or flicked down. */
export function shouldCloseSheet({ offset, height, velocity }: SheetRelease): boolean {
    if (offset <= 0) {
        return false;
    }
    return offset >= height * SHEET_CLOSE_FRACTION || velocity > SHEET_FLICK_PX_PER_MS;
}

/** Snap decision for a closed sheet dragged up from its pill: open when it is
 * pulled up far enough, or flicked up. */
export function shouldOpenSheet({ offset, height, velocity }: SheetRelease): boolean {
    return offset <= height * (1 - SHEET_CLOSE_FRACTION) || velocity < -SHEET_FLICK_PX_PER_MS;
}

// Where the focus goes in a menu list for a navigation key: the next or previous item (wrapping
// at the ends), the first with Home, the last with End. Pure, so the wrap rules are tested
// without a DOM.

const MENU_NAV_KEYS = new Set(['ArrowDown', 'ArrowUp', 'Home', 'End']);

/** The keys that move the focus through a menu list. */
export function isMenuNavKey(key: string): boolean {
    return MENU_NAV_KEYS.has(key);
}

/**
 * The index to focus. `at` is the focused item's index (-1 when it is not in the list); `count`
 * is the number of items. Returns -1 for an empty list.
 */
export function menuFocusIndex(key: string, at: number, count: number): number {
    if (count === 0) {
        return -1;
    }
    if (key === 'Home') {
        return 0;
    }
    if (key === 'End') {
        return count - 1;
    }
    const step = key === 'ArrowDown' ? 1 : -1;
    return (at + step + count) % count;
}

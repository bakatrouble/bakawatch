// Collapsible room sidebar state, persisted per browser.

import { useLocalStorage, useMediaQuery } from '@vueuse/core';
import { computed } from 'vue';

export const SIDEBAR_STORAGE_KEY = 'bakawatch.room.sidebar';

export type SidebarStoredState = 'open' | 'collapsed';

export function serializeSidebarState(collapsed: boolean): SidebarStoredState {
    return collapsed ? 'collapsed' : 'open';
}

/**
 * Pure restore logic: a stored 'open'/'collapsed' value wins; anything else
 * (absent, corrupt) falls back to the viewport default (collapsed on narrow
 * screens). Split out so it is unit-testable without window/localStorage.
 */
export function resolveSidebarCollapsed(stored: string | null, wideViewport: boolean): boolean {
    if (stored === 'open') {
        return false;
    }
    if (stored === 'collapsed') {
        return true;
    }
    return !wideViewport;
}

const WIDE_VIEWPORT_QUERY = '(min-width: 1024px)';

export function useSidebarCollapsed() {
    // Read once, like the previous onMounted read, so later viewport resizes
    // never flip the sidebar on their own.
    const wideInitial = useMediaQuery(WIDE_VIEWPORT_QUERY).value;
    // Same key and same raw string format as before. Writes happen only when
    // the value changes (toggle/expand): no default write on mount, no
    // cross-tab listener, synchronous writes, silent when storage fails.
    const storedState = useLocalStorage<string>(
        SIDEBAR_STORAGE_KEY,
        serializeSidebarState(!wideInitial),
        {
            writeDefaults: false,
            listenToStorageChanges: false,
            flush: 'sync',
            initOnMounted: true,
            onError: () => undefined,
        },
    );
    const sidebarCollapsed = computed<boolean>({
        get: () => resolveSidebarCollapsed(storedState.value, wideInitial),
        set: (collapsed: boolean) => {
            storedState.value = serializeSidebarState(collapsed);
        },
    });
    const panelOpen = computed(() => !sidebarCollapsed.value);

    function toggleSidebar(): void {
        sidebarCollapsed.value = !sidebarCollapsed.value;
    }

    function expandSidebar(): void {
        if (sidebarCollapsed.value) {
            sidebarCollapsed.value = false;
        }
    }

    return { sidebarCollapsed, panelOpen, toggleSidebar, expandSidebar };
}

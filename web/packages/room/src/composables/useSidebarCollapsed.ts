// Collapsible room sidebar state, persisted per browser.

import { useLocalStorage, useMediaQuery } from '@vueuse/core';
import { computed } from 'vue';

const SIDEBAR_STORAGE_KEY = 'bakawatch.room.sidebar';

type SidebarStoredState = 'open' | 'collapsed';

function serializeSidebarState(collapsed: boolean): SidebarStoredState {
    return collapsed ? 'collapsed' : 'open';
}

/**
 * Pure restore logic: a stored 'open'/'collapsed' value wins; anything else
 * (absent, corrupt) falls back to the viewport default (collapsed on narrow
 * screens). Split out so it is unit-testable without window/localStorage.
 */
function resolveSidebarCollapsed(stored: string | null, wideViewport: boolean): boolean {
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
            flush: 'sync',
            initOnMounted: true,
            listenToStorageChanges: false,
            onError: () => undefined,
            writeDefaults: false,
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

    return { expandSidebar, panelOpen, sidebarCollapsed, toggleSidebar };
}

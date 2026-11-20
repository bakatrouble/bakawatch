// Collapsible room sidebar state, persisted per browser.
import { computed, onMounted, ref } from 'vue';

export const SIDEBAR_STORAGE_KEY = 'bakasync.room.sidebar';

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

export function useSidebarCollapsed() {
    const sidebarCollapsed = ref(false);
    const panelOpen = computed(() => !sidebarCollapsed.value);

    function persist(): void {
        try {
            window.localStorage.setItem(
                SIDEBAR_STORAGE_KEY,
                serializeSidebarState(sidebarCollapsed.value),
            );
        } catch {
            // Private mode or blocked storage: keep the in-memory state.
        }
    }

    function toggleSidebar(): void {
        sidebarCollapsed.value = !sidebarCollapsed.value;
        persist();
    }

    function expandSidebar(): void {
        if (sidebarCollapsed.value) {
            sidebarCollapsed.value = false;
            persist();
        }
    }

    onMounted(() => {
        let stored: string | null = null;
        try {
            stored = window.localStorage.getItem(SIDEBAR_STORAGE_KEY);
        } catch {
            stored = null;
        }
        sidebarCollapsed.value = resolveSidebarCollapsed(
            stored,
            window.matchMedia('(min-width: 1024px)').matches,
        );
    });

    return { sidebarCollapsed, panelOpen, toggleSidebar, expandSidebar };
}

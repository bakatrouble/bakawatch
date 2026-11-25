// Room page shell: the sidebar's collapsed state, the narrow-screen container
// (bottom sheet or side panel) and its gestures, plus the tab/settings flags
// the shell renders. The page owns the element refs and passes them in.

import { type Ref, ref, watch } from 'vue';
import type { SidebarTab } from '../components/room/sidebar-tab';
import { useBottomSheet } from './useBottomSheet';
import { useMobileRoomLayout } from './useMobileRoomLayout';
import { useRoomSidePanel } from './useRoomSidePanel';
import { useSidebarCollapsed } from './useSidebarCollapsed';

// The page's template refs: the header toggle, the layout box, and the
// sidebar panel with the sheet's body inside it.
export interface RoomShellElements {
    headerRef: Ref<{ focusToggle: () => void } | null>;
    layoutRef: Ref<HTMLElement | null>;
    panelRef: Ref<HTMLElement | null>;
    sheetBodyRef: Ref<HTMLElement | null>;
}

export function useRoomShell(elements: RoomShellElements) {
    const { headerRef, layoutRef, panelRef, sheetBodyRef } = elements;
    const { sidebarCollapsed, panelOpen, toggleSidebar } = useSidebarCollapsed();
    // Narrow screens: the sidebar is a bottom sheet or a side panel, per the
    // device setting. Only the container differs between the two.
    const { sheetMode } = useMobileRoomLayout();
    const { mobilePanelOpen } = useRoomSidePanel({
        layoutEl: layoutRef,
        panelEl: panelRef,
        collapsed: sidebarCollapsed,
        focusToggle: () => headerRef.value?.focusToggle(),
        sheetMode,
    });
    const sheet = useBottomSheet({
        sheetEl: panelRef,
        layoutEl: layoutRef,
        bodyEl: sheetBodyRef,
        enabled: sheetMode,
        collapsed: sidebarCollapsed,
    });

    // The header toggle closes the sheet with the same animation as its X.
    function onToggleClick(): void {
        if (sheetMode.value && panelOpen.value) {
            sheet.close();
        } else {
            toggleSidebar();
        }
    }
    const panelTab = ref<SidebarTab>('playlist');
    // The Watchers tab exists only in the bottom sheet: leaving it falls back to Playlist.
    watch(sheetMode, (open) => {
        if (!open && panelTab.value === 'watchers') {
            panelTab.value = 'playlist';
        }
    });
    const settingsOpen = ref(false);

    return {
        sidebarCollapsed,
        panelOpen,
        sheetMode,
        mobilePanelOpen,
        sheet,
        onToggleClick,
        panelTab,
        settingsOpen,
    };
}

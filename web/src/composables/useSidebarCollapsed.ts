// Collapsible room sidebar state, persisted per browser.
import { computed, onMounted, ref } from 'vue'

export const SIDEBAR_STORAGE_KEY = 'bakasync.room.sidebar'

export function useSidebarCollapsed() {
  const sidebarCollapsed = ref(false)
  const panelOpen = computed(() => !sidebarCollapsed.value)

  function persist(): void {
    try {
      window.localStorage.setItem(
        SIDEBAR_STORAGE_KEY,
        sidebarCollapsed.value ? 'collapsed' : 'open',
      )
    } catch {
      // Private mode or blocked storage: keep the in-memory state.
    }
  }

  function toggleSidebar(): void {
    sidebarCollapsed.value = !sidebarCollapsed.value
    persist()
  }

  function expandSidebar(): void {
    if (sidebarCollapsed.value) {
      sidebarCollapsed.value = false
      persist()
    }
  }

  onMounted(() => {
    let stored: string | null = null
    try {
      stored = window.localStorage.getItem(SIDEBAR_STORAGE_KEY)
    } catch {
      stored = null
    }
    if (stored === 'open') {
      sidebarCollapsed.value = false
      return
    }
    if (stored === 'collapsed') {
      sidebarCollapsed.value = true
      return
    }
    sidebarCollapsed.value = !window.matchMedia('(min-width: 1024px)').matches
  })

  return { sidebarCollapsed, panelOpen, toggleSidebar, expandSidebar }
}

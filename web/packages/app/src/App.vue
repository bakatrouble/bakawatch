<script setup lang="ts">
import AuthModal from '@bakawatch/account/components/auth/AuthModal.vue';
import AccountDialog from '@bakawatch/account/components/dialogs/AccountDialog.vue';
import MyRoomsDialog from '@bakawatch/account/components/dialogs/MyRoomsDialog.vue';
import SettingsDialog from '@bakawatch/account/components/dialogs/SettingsDialog.vue';
import AppFooter from '@bakawatch/common/components/AppFooter.vue';
import AppHeader from '@bakawatch/common/components/AppHeader.vue';
import { useAccountDialogStore } from '@bakawatch/common/stores/account-dialog.ts';
import { useMyRoomsStore } from '@bakawatch/common/stores/my-rooms.ts';
import { useSettingsDialogStore } from '@bakawatch/core/stores/settings-dialog.ts';
import { Toaster } from '@bakawatch/ui/components/sonner/index.ts';
import { TooltipProvider } from '@bakawatch/ui/components/tooltip/index.ts';
import { useEventListener } from '@vueuse/core';
import { computed, onMounted, ref } from 'vue';
import { useRoute } from 'vue-router';

// The room page renders its own compact top bar and footer, so the
// global shell chrome hides there and stays everywhere else.
const route = useRoute();
const accountDialogStore = useAccountDialogStore();
const myRooms = useMyRoomsStore();
const settingsDialogStore = useSettingsDialogStore();
// Reference pages render their own minimal bar (toggle + back link),
// so the global shell chrome hides there just like in rooms.
const isBare = computed(() => route.name === 'room' || route.path.startsWith('/docs'));
// Toasts portal to the body, which the browser does not show while an element is
// fullscreen. In fullscreen they portal into the fullscreen element instead (the same
// target the subtitle style dialog uses).
const inFullscreen = ref(false);
function syncFullscreen(): void {
    inFullscreen.value = document.fullscreenElement !== null;
}
onMounted(syncFullscreen);
useEventListener(document, 'fullscreenchange', syncFullscreen);
// The toaster portals to the body, or into the fullscreen element while one is open
// (the same target the subtitle style dialog uses), since the body is not shown then.
const toasterTarget = computed<string | HTMLElement>(() => {
    const fullscreen = document.fullscreenElement;
    return inFullscreen.value && fullscreen instanceof HTMLElement ? fullscreen : 'body';
});
</script>

<template>
    <tooltip-provider>
        <div class="app-root app-shell">
            <app-header v-if="!isBare" limited class="border-b border-border" />
            <div class="flex flex-1 flex-col">
                <router-view />
            </div>
            <app-footer v-if="!isBare" class="border-t border-border" />
            <auth-modal />
            <account-dialog v-model:open="accountDialogStore.open" />
            <my-rooms-dialog v-model:open="myRooms.open" />
            <settings-dialog v-model:open="settingsDialogStore.open" />
            <teleport :to="toasterTarget">
                <toaster position="bottom-center" />
            </teleport>
        </div>
    </tooltip-provider>
</template>

<style scoped>
@reference "@bakawatch/ui/style.css";

.app-root {
    @apply flex min-h-screen flex-col bg-background text-foreground;
}
</style>

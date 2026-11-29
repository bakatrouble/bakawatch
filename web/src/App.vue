<script setup lang="ts">
    import { useEventListener } from '@vueuse/core';
    import { computed, onMounted, ref } from 'vue';
    import { useRoute } from 'vue-router';
    import { Toaster } from '@/components/ui/sonner';
    import { TooltipProvider } from '@/components/ui/tooltip';
    import logoSvg from '../assets/favicon.svg';
    import AccountControls from './components/account/AccountControls.vue';
    import AuthModal from './components/auth/AuthModal.vue';
    import BuildRevision from './components/common/BuildRevision.vue';
    import AccountDialog from './components/dialogs/AccountDialog.vue';
    import MyRoomsDialog from './components/dialogs/MyRoomsDialog.vue';
    import SettingsDialog from './components/dialogs/SettingsDialog.vue';
    import { useAccountDialogStore } from './stores/account-dialog';
    import { useMyRoomsStore } from './stores/my-rooms';
    import { useSettingsDialogStore } from './stores/settings-dialog';

    // The room page renders its own compact top bar and footer, so the
    // global shell chrome hides there and stays everywhere else.
    const route = useRoute();
    const accountDialog = useAccountDialogStore();
    const myRooms = useMyRoomsStore();
    const settingsDialog = useSettingsDialogStore();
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
            <header v-if="!isBare" class="border-b border-border">
                <div class="app-header-inner">
                    <router-link
                        to="/"
                        class="flex items-center gap-2 text-sm font-semibold tracking-tight"
                    >
                        <img :src="logoSvg" alt="" width="24" height="24" class="size-6">
                        bakawatch
                    </router-link>
                    <nav class="flex items-center gap-1 text-sm" aria-label="account">
                        <account-controls />
                    </nav>
                </div>
            </header>
            <div class="flex-1">
                <router-view />
            </div>
            <footer v-if="!isBare" class="border-t border-border">
                <div class="app-footer-inner">
                    <p>&copy; 2026 bakawatch <build-revision /></p>
                    <router-link to="/docs/scalar/rest" class="hover:text-foreground"
                        >API docs</router-link
                    >
                </div>
            </footer>
            <auth-modal />
            <account-dialog v-model:open="accountDialog.open" />
            <my-rooms-dialog v-model:open="myRooms.open" />
            <settings-dialog v-model:open="settingsDialog.open" />
            <teleport :to="toasterTarget">
                <toaster position="bottom-center" />
            </teleport>
        </div>
    </tooltip-provider>
</template>

<style scoped>
    @reference "./style.css";

    .app-root {
        @apply flex min-h-screen flex-col bg-background text-foreground;
    }

    .app-header-inner {
        @apply mx-auto flex h-12 max-w-5xl items-center justify-between px-4;
    }

    .app-footer-inner {
        @apply mx-auto flex max-w-5xl flex-wrap items-center justify-between gap-2 px-4 py-3 text-xs text-muted-foreground;
    }
</style>

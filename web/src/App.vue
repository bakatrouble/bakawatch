<script setup lang="ts">
    import UApp from '@nuxt/ui/components/App.vue';
    import { computed } from 'vue';
    import { useRoute } from 'vue-router';
    import AuthModal from './components/auth/AuthModal.vue';
    import AccountDialog from './components/dialogs/AccountDialog.vue';
    import MyRoomsDialog from './components/dialogs/MyRoomsDialog.vue';
    import { useAccountDialogStore } from './stores/account-dialog';
    import { useAuthModalStore } from './stores/auth-modal';
    import { useMyRoomsStore } from './stores/my-rooms';
    import { useSessionStore } from './stores/session';

    // The room page renders its own compact top bar and footer, so the
    // global shell chrome hides there and stays everywhere else.
    const route = useRoute();
    const authModal = useAuthModalStore();
    const accountDialog = useAccountDialogStore();
    const sessionStore = useSessionStore();
    const myRooms = useMyRoomsStore();
    // Reference pages render their own minimal bar (toggle + back link),
    // so the global shell chrome hides there just like in rooms.
    const isBare = computed(() => route.name === 'room' || route.path.startsWith('/docs'));
    const isLoggedIn = computed(() => sessionStore.session.status === 'logged-in');
</script>

<template>
    <u-app :toaster="{ position: 'bottom-center' }">
        <div class="app-root app-shell">
            <header v-if="!isBare" class="border-b border-border">
                <div class="app-header-inner">
                    <router-link
                        to="/"
                        class="flex items-center gap-2 text-sm font-semibold tracking-tight"
                    >
                        <img :src="'/logo.svg'" alt="" width="24" height="24" class="size-6">
                        bakawatch
                    </router-link>
                    <nav class="flex items-center gap-1 text-sm" aria-label="account">
                        <button
                            v-if="isLoggedIn"
                            class="app-nav-button"
                            type="button"
                            @click="myRooms.show()"
                        >
                            My rooms
                        </button>
                        <button
                            v-if="!isLoggedIn"
                            class="app-nav-button"
                            type="button"
                            @click="authModal.openLogin()"
                        >
                            Log in
                        </button>
                        <button
                            v-if="!isLoggedIn"
                            class="app-nav-button"
                            type="button"
                            @click="authModal.openRegister()"
                        >
                            Register
                        </button>
                    </nav>
                </div>
            </header>
            <div class="flex-1">
                <router-view />
            </div>
            <footer v-if="!isBare" class="border-t border-border">
                <div class="app-footer-inner">
                    <p>&copy; 2026 bakawatch</p>
                    <nav class="row-3" aria-label="legal">
                        <router-link to="/imprint" class="hover:text-foreground"
                            >Imprint</router-link
                        >
                        <router-link to="/privacy" class="hover:text-foreground"
                            >Privacy</router-link
                        >
                        <router-link to="/terms" class="hover:text-foreground">Terms</router-link>
                        <router-link to="/docs/scalar/rest" class="hover:text-foreground"
                            >API docs</router-link
                        >
                    </nav>
                </div>
            </footer>
            <auth-modal />
            <account-dialog v-model:open="accountDialog.open" />
            <my-rooms-dialog v-model:open="myRooms.open" />
        </div>
    </u-app>
</template>

<style scoped>
    @reference "./style.css";

    .app-root {
        @apply flex min-h-screen flex-col bg-background text-foreground;
    }

    .app-header-inner {
        @apply mx-auto flex h-12 max-w-5xl items-center justify-between px-4;
    }

    .app-nav-button {
        @apply rounded px-2 py-1 text-muted-foreground hover:text-foreground;
    }

    .app-footer-inner {
        @apply mx-auto flex max-w-5xl flex-wrap items-center justify-between gap-2 px-4 py-3 text-xs text-muted-foreground;
    }
</style>

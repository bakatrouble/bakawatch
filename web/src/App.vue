<script setup lang="ts">
  import UApp from '@nuxt/ui/components/App.vue'
  import { computed, ref } from 'vue'
  import { useRoute } from 'vue-router'
  import AuthModal from './components/AuthModal.vue'
  import MyRoomsDialog from './components/MyRoomsDialog.vue'
  import { useAuthModalStore } from './stores/auth-modal'
  import { useMyRoomsStore } from './stores/my-rooms'
  import { useSessionStore } from './stores/session'

  // The room page renders its own compact top bar and footer, so the
  // global shell chrome hides there and stays everywhere else.
  const route = useRoute()
  const authModal = useAuthModalStore()
  const sessionStore = useSessionStore()
  const myRooms = useMyRoomsStore()
  const isRoom = computed(() => route.name === 'room')
  const isLoggedIn = computed(() => sessionStore.session.status === 'logged-in')
  const myRoomsOpen = ref(false)

  function openMyRooms(): void {
    myRoomsOpen.value = true
    void myRooms.load()
  }
</script>

<template>
  <u-app>
    <div class="app-shell flex min-h-screen flex-col bg-background text-foreground">
      <header v-if="!isRoom" class="border-b border-border">
        <div class="mx-auto flex h-12 max-w-5xl items-center justify-between px-4">
          <router-link to="/" class="text-sm font-semibold tracking-tight"> bakasync </router-link>
          <nav class="flex items-center gap-1 text-sm" aria-label="account">
            <button
              v-if="isLoggedIn"
              class="rounded px-2 py-1 text-muted-foreground hover:text-foreground"
              type="button"
              @click="openMyRooms"
            >
              My rooms
            </button>
            <button
              v-if="!isLoggedIn"
              class="rounded px-2 py-1 text-muted-foreground hover:text-foreground"
              type="button"
              @click="authModal.openLogin()"
            >
              Log in
            </button>
            <button
              v-if="!isLoggedIn"
              class="rounded px-2 py-1 text-muted-foreground hover:text-foreground"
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
      <footer v-if="!isRoom" class="border-t border-border">
        <div
          class="mx-auto flex max-w-5xl flex-wrap items-center justify-between gap-2 px-4 py-3 text-xs text-muted-foreground"
        >
          <p>&copy; 2026 bakasync</p>
          <nav class="flex items-center gap-3" aria-label="legal">
            <router-link to="/imprint" class="hover:text-foreground">Imprint</router-link>
            <router-link to="/privacy" class="hover:text-foreground">Privacy</router-link>
            <router-link to="/terms" class="hover:text-foreground">Terms</router-link>
          </nav>
        </div>
      </footer>
      <auth-modal />
      <my-rooms-dialog v-model:open="myRoomsOpen" />
    </div>
  </u-app>
</template>

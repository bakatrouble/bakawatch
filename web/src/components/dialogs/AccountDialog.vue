// Account dialog (PLAN §2.1, §2.10): profile, OIDC link/unlink (real GET // navigation + DELETE
/api/auth/oidc/link), add or change password (real // POST /api/account/password), logout (real POST
/api/auth/logout). // Mounted once in App.vue next to MyRoomsDialog; opened from the header //
Profile item or the /account route entry via the account-dialog store.
<script setup lang="ts">
  import UButton from '@nuxt/ui/components/Button.vue'
  import UModal from '@nuxt/ui/components/Modal.vue'
  import { computed, ref, watch } from 'vue'
  import { useRouter } from 'vue-router'
  import { api } from '../../api'
  import { useLogoutMutation, useUnlinkOidcMutation } from '../../api/mutations'
  import { useSession } from '../../composables/useSession'
  import PasswordForm from '../auth/PasswordForm.vue'

  const props = defineProps<{ open: boolean }>()
  const emit = defineEmits<(event: 'update:open', value: boolean) => void>()

  const router = useRouter()
  const { session, fetchMe } = useSession()
  const logoutMutation = useLogoutMutation()
  const unlinkOidcMutation = useUnlinkOidcMutation()

  const error = ref('')
  const busy = ref(false)

  const isOpen = computed({
    get: () => props.open,
    set: (value: boolean) => emit('update:open', value),
  })

  function onOpenChange(next: boolean): void {
    emit('update:open', next)
  }

  function close(): void {
    emit('update:open', false)
  }

  // The password form shows when the account has a local password
  // (change) or when adding one is allowed: /api/me reports 'local' in
  // loginMethods exactly when a password is set, so any logged-in user
  // without it is an OIDC-only account that may add one (§2.10).
  const showPasswordForm = computed(
    () => session.value.hasPassword || !session.value.loginMethods.includes('local'),
  )

  // GET /api/auth/oidc/link answers 302 to the IdP, so linking is a
  // plain navigation; the link callback answers JSON (no redirect), so
  // the user returns to the app manually.
  function onLink(): void {
    error.value = ''
    api.auth.startOidcLink()
  }

  async function onUnlink(): Promise<void> {
    busy.value = true
    error.value = ''
    try {
      // /api/me lists 'local' exactly when a password is set, so the OIDC
      // provider is the first other login method (default 'oidc').
      const provider = session.value.loginMethods.find((m) => m !== 'local') ?? 'oidc'
      await unlinkOidcMutation.mutateAsync(provider)
      await fetchMe()
    } catch (err) {
      error.value = err instanceof Error ? err.message : 'Unlink failed.'
    } finally {
      busy.value = false
    }
  }

  async function onLogout(): Promise<void> {
    busy.value = true
    error.value = ''
    try {
      await logoutMutation.mutateAsync()
      await fetchMe()
      close()
      await router.push('/')
    } catch (err) {
      error.value = err instanceof Error ? err.message : 'Logout failed.'
    } finally {
      busy.value = false
    }
  }

  // The dialog mounts once in App.vue, so session data is refreshed on
  // every open rather than on mount.
  watch(
    () => props.open,
    (isOpenNow) => {
      if (isOpenNow) {
        error.value = ''
        void fetchMe()
      }
    },
  )
</script>

<template>
  <u-modal
    :open="isOpen"
    title="Account"
    description="Manage your profile, login methods, and password."
    @update:open="onOpenChange"
  >
    <template #body>
      <div class="flex flex-col gap-4 text-sm">
        <p v-if="error !== ''" class="text-sm text-red-400">{{ error }}</p>
        <section aria-label="profile">
          <p>Username: {{ session.username }}</p>
          <p class="mt-1 text-muted-foreground">Role: {{ session.role }}</p>
          <p class="mt-1 text-muted-foreground">
            Login methods: {{ session.loginMethods.join(', ') || 'none' }}
          </p>
          <div class="mt-4 flex flex-wrap gap-2">
            <u-button
              color="neutral"
              variant="subtle"
              type="button"
              :disabled="busy"
              @click="onLink"
            >
              Link OIDC
            </u-button>
            <u-button
              color="neutral"
              variant="subtle"
              type="button"
              :disabled="busy"
              @click="onUnlink"
            >
              Unlink OIDC
            </u-button>
            <u-button color="neutral" variant="subtle" type="button" @click="onLogout">
              Log out
            </u-button>
          </div>
        </section>
        <password-form
          v-if="showPasswordForm"
          :has-password="session.hasPassword"
          @saved="fetchMe"
        />
      </div>
    </template>
  </u-modal>
</template>

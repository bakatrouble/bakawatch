// Account page (PLAN §2.1, §2.10): profile, OIDC link/unlink (real GET // navigation + DELETE
/api/auth/oidc/link), add or change password (real // POST /api/account/password), logout (real POST
/api/auth/logout).
<script setup lang="ts">
  import UButton from '@nuxt/ui/components/Button.vue'
  import { computed, onMounted, ref } from 'vue'
  import { useRouter } from 'vue-router'
  import { api } from '../api'
  import { useLogoutMutation, useUnlinkOidcMutation } from '../api/mutations'
  import PasswordForm from '../components/auth/PasswordForm.vue'
  import { useSession } from '../composables/useSession'

  const router = useRouter()
  const { session, fetchMe } = useSession()
  const logoutMutation = useLogoutMutation()
  const unlinkOidcMutation = useUnlinkOidcMutation()

  const error = ref('')
  const busy = ref(false)

  // The password form shows when the account has a local password
  // (change) or when adding one is allowed: /api/me reports 'local' in
  // loginMethods exactly when a password is set, so any logged-in user
  // without it is an OIDC-only account that may add one (§2.10).
  const showPasswordForm = computed(
    () => session.value.hasPassword || !session.value.loginMethods.includes('local'),
  )

  // GET /api/auth/oidc/link answers 302 to the IdP, so linking is a
  // plain navigation; the link callback lands back on the account page.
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
      await router.push('/')
    } catch (err) {
      error.value = err instanceof Error ? err.message : 'Logout failed.'
    } finally {
      busy.value = false
    }
  }

  onMounted(() => {
    void fetchMe()
  })
</script>

<template>
  <main class="mx-auto flex max-w-2xl flex-col gap-4 px-4 pb-16">
    <section class="pt-16 sm:pt-20">
      <h1 class="text-3xl font-bold tracking-tight">Account</h1>
      <p class="mt-2 text-sm text-muted-foreground">
        Manage your profile, login methods, and password.
      </p>
    </section>
    <p v-if="error !== ''" class="text-sm text-red-400">{{ error }}</p>
    <section
      class="rounded-2xl border border-border bg-card p-6 text-sm shadow-lg"
      aria-label="profile"
    >
      <p>Username: {{ session.username }}</p>
      <p class="mt-1 text-muted-foreground">Role: {{ session.role }}</p>
      <p class="mt-1 text-muted-foreground">
        Login methods: {{ session.loginMethods.join(', ') || 'none' }}
      </p>
      <div class="mt-4 flex flex-wrap gap-2">
        <u-button color="neutral" variant="subtle" type="button" :disabled="busy" @click="onLink">
          Link OIDC
        </u-button>
        <u-button color="neutral" variant="subtle" type="button" :disabled="busy" @click="onUnlink">
          Unlink OIDC
        </u-button>
        <u-button color="neutral" variant="subtle" type="button" @click="onLogout"
          >Log out</u-button
        >
      </div>
    </section>
    <password-form v-if="showPasswordForm" :has-password="session.hasPassword" @saved="fetchMe" />
  </main>
</template>

// Global auth dialog: one Dialog hosting the login and register forms with // a link to switch
mode. Mounted once in App.vue; opened from the header or // the /login + /register routes. Success
closes the dialog and stays put.
<script setup lang="ts">
  import { storeToRefs } from 'pinia'
  import {
    Dialog as UiDialog,
    DialogContent as UiDialogContent,
    DialogDescription as UiDialogDescription,
    DialogHeader as UiDialogHeader,
    DialogTitle as UiDialogTitle,
  } from '@/components/ui/dialog'
  import { useAuthModalStore } from '../stores/auth-modal'
  import LoginForm from './LoginForm.vue'
  import RegisterForm from './RegisterForm.vue'

  const store = useAuthModalStore()
  const { open, mode } = storeToRefs(store)

  function onOpenChange(next: boolean): void {
    if (!next) {
      store.close()
    }
  }

  function onSuccess(): void {
    store.close()
  }
</script>

<template>
  <ui-dialog :open="open" @update:open="onOpenChange">
    <ui-dialog-content :aria-label="mode === 'login' ? 'log in' : 'register'">
      <ui-dialog-header>
        <ui-dialog-title>{{ mode === 'login' ? 'Log in' : 'Register' }}</ui-dialog-title>
        <ui-dialog-description>
          {{
            mode === 'login'
              ? 'Welcome back — log in to manage rooms and settings.'
              : 'Create an account to host rooms with a custom slug.'
          }}
        </ui-dialog-description>
      </ui-dialog-header>
      <login-form v-if="mode === 'login'" id-prefix="modal-login" @success="onSuccess" />
      <register-form v-else id-prefix="modal-register" @success="onSuccess" />
      <p class="mt-4 text-center text-sm text-muted-foreground">
        <template v-if="mode === 'login'">
          No account?
          <button
            class="underline underline-offset-4 hover:text-foreground"
            type="button"
            @click="store.setMode('register')"
          >
            Register
          </button>
        </template>
        <template v-else>
          Have an account?
          <button
            class="underline underline-offset-4 hover:text-foreground"
            type="button"
            @click="store.setMode('login')"
          >
            Log in
          </button>
        </template>
      </p>
    </ui-dialog-content>
  </ui-dialog>
</template>

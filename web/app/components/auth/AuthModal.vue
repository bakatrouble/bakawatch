<!--
  Global auth dialog: one modal hosting the login and register forms, with a
  link to switch mode. Mounted once in App.vue and opened from the header or
  by the auth guard. A successful login goes to the page the guard remembered,
  if any; otherwise the dialog closes and the visitor stays where they are.

  The dialog shell and both forms use shadcn-vue components from
  src/components/ui.
-->
<script setup lang="ts">
    import { storeToRefs } from 'pinia';
    import { computed } from 'vue';
    import { useRouter } from 'vue-router';
    import AuthSignIn from '@/components/blocks/AuthSignIn.vue';
    import AuthSignUp from '@/components/blocks/AuthSignUp.vue';
    import {
        DialogContent,
        DialogDescription,
        DialogHeader,
        DialogTitle,
        Dialog as UiDialog,
    } from '@/components/ui/dialog';
    import { useAuthModalStore } from '../../stores/auth-modal';

    const store = useAuthModalStore();
    const router = useRouter();
    const { open, mode } = storeToRefs(store);

    function onOpenChange(next: boolean): void {
        if (!next) {
            store.close();
        }
    }

    function onSuccess(): void {
        const next = store.takeAfterLogin();
        store.close();
        if (next !== null) {
            void router.push(next);
        }
    }
</script>

<template>
    <ui-dialog :open="open" @update:open="onOpenChange">
        <dialog-content class="max-w-sm!" data-testid="auth-modal">
            <auth-sign-in
                v-if="mode === 'login'"
                title="Sign in"
                id-prefix="modal-login"
                @success="onSuccess"
                @switch="store.setMode('register')"
            />
            <auth-sign-up
                v-else
                title="Sign up"
                id-prefix="modal-register"
                @success="onSuccess"
                @switch="store.setMode('login')"
            />
        </dialog-content>
    </ui-dialog>
</template>

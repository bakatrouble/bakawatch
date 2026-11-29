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

    const title = computed(() => (mode.value === 'login' ? 'Log in' : 'Register'));
    const description = computed(() =>
        mode.value === 'login'
            ? 'Welcome back — log in to manage rooms and settings.'
            : 'Create an account to host rooms with a custom slug.',
    );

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
        <dialog-content>
            <!-- The dialog name for screen readers; the card below shows the same text. -->
            <dialog-header class="sr-only">
                <dialog-title as="div">{{ title }}</dialog-title>
                <dialog-description>{{ description }}</dialog-description>
            </dialog-header>
            <auth-sign-in
                v-if="mode === 'login'"
                :title="title"
                :description="description"
                id-prefix="modal-login"
                @success="onSuccess"
            />
            <auth-sign-up
                v-else
                :title="title"
                :description="description"
                id-prefix="modal-register"
                @success="onSuccess"
            />
            <p class="form-note">
                <template v-if="mode === 'login'">
                    No account?
                    <button class="link-inline" type="button" @click="store.setMode('register')">
                        Register
                    </button>
                </template>
                <template v-else>
                    Have an account?
                    <button class="link-inline" type="button" @click="store.setMode('login')">
                        Log in
                    </button>
                </template>
            </p>
        </dialog-content>
    </ui-dialog>
</template>

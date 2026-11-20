// Global auth dialog: one modal hosting the login and register forms with // a link to switch //
mode. Mounted once in App.vue; opened from the header or // the /login + /register routes. Success
// closes the dialog and stays put. // // Nuxt UI: the dialog shell is UModal; both forms use Nuxt
UI components (isolated to this file, LoginForm.vue, RegisterForm.vue, and UApp in // App.vue).
<script setup lang="ts">
    import UModal from '@nuxt/ui/components/Modal.vue';
    import { storeToRefs } from 'pinia';
    import { computed } from 'vue';
    import { useAuthModalStore } from '../../stores/auth-modal';
    import LoginForm from './LoginForm.vue';
    import RegisterForm from './RegisterForm.vue';

    const store = useAuthModalStore();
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
        store.close();
    }
</script>

<template>
    <u-modal :open="open" :title="title" :description="description" @update:open="onOpenChange">
        <template #body>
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
        </template>
    </u-modal>
</template>

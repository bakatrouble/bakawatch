// /register route: opens the global auth modal over the app shell and // renders the same
registration form inline. When the modal closes, the // route is replaced with / so the URL never
sticks on a dialog route.
<script setup lang="ts">
    import { onMounted, watch } from 'vue';
    import { useRouter } from 'vue-router';
    import RegisterForm from '../components/auth/RegisterForm.vue';
    import { useAuthModalStore } from '../stores/auth-modal';

    const router = useRouter();
    const authModal = useAuthModalStore();

    async function onSuccess(): Promise<void> {
        await router.push('/');
    }

    onMounted(() => {
        authModal.openRegister();
    });

    watch(
        () => authModal.open,
        (isOpen) => {
            if (!isOpen) {
                void router.replace('/');
            }
        },
    );
</script>

<template>
    <main class="register-page">
        <section class="page-hero">
            <h1 class="text-4xl font-bold tracking-tight">Register</h1>
            <p class="register-tagline">Create an account to host rooms with a custom slug.</p>
        </section>
        <section class="mt-8 panel-card" aria-label="register">
            <register-form @success="onSuccess" />
        </section>
        <p class="form-note">
            Have an account?
            <router-link class="link-inline" :to="{ name: 'login' }"> Log in </router-link>
        </p>
    </main>
</template>

<style scoped>
    @reference "../style.css";

    .register-page {
        @apply mx-auto flex max-w-sm flex-col px-4 pb-16;
    }

    .register-tagline {
        @apply mt-3 max-w-xs text-sm text-balance text-muted-foreground;
    }
</style>

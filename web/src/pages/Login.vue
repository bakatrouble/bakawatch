// /login route: opens the global auth modal over the app shell and renders // the same login form
inline. When the modal closes, the route is replaced // with the redirect target (if logged in) or /
so the URL never sticks on // a dialog route. The router guard in src/router/index.ts is unchanged.
<script setup lang="ts">
    import { onMounted, watch } from 'vue';
    import { useRoute, useRouter } from 'vue-router';
    import LoginForm from '../components/auth/LoginForm.vue';
    import { useSession } from '../composables/useSession';
    import { useAuthModalStore } from '../stores/auth-modal';

    const router = useRouter();
    const route = useRoute();
    const authModal = useAuthModalStore();
    const { session } = useSession();

    function redirectTarget(): string {
        return typeof route.query.redirect === 'string' ? route.query.redirect : '/';
    }

    async function onSuccess(): Promise<void> {
        await router.push(redirectTarget());
    }

    onMounted(() => {
        authModal.openLogin();
    });

    watch(
        () => authModal.open,
        (isOpen) => {
            if (!isOpen) {
                const target = session.value.status === 'logged-in' ? redirectTarget() : '/';
                void router.replace(target);
            }
        },
    );
</script>

<template>
    <main class="login-page">
        <section class="page-hero">
            <h1 class="text-4xl font-bold tracking-tight">Log in</h1>
            <p class="login-tagline">Welcome back — log in to manage rooms and settings.</p>
        </section>
        <section class="mt-8 panel-card" aria-label="log in">
            <login-form @success="onSuccess" />
        </section>
        <p class="form-note">
            No account?
            <router-link class="link-inline" :to="{ name: 'register' }"> Register </router-link>
        </p>
    </main>
</template>

<style scoped>
    @reference "../style.css";

    .login-page {
        @apply mx-auto flex max-w-sm flex-col px-4 pb-16;
    }

    .login-tagline {
        @apply mt-3 max-w-xs text-sm text-balance text-muted-foreground;
    }
</style>

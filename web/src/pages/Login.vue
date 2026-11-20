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
    <main class="mx-auto flex max-w-sm flex-col px-4 pb-16">
        <section class="flex flex-col items-center pt-16 text-center sm:pt-24">
            <h1 class="text-4xl font-bold tracking-tight">Log in</h1>
            <p class="mt-3 max-w-xs text-balance text-sm text-muted-foreground">
                Welcome back — log in to manage rooms and settings.
            </p>
        </section>
        <section
            class="mt-8 rounded-2xl border border-border bg-card p-6 shadow-lg"
            aria-label="log in"
        >
            <login-form @success="onSuccess" />
        </section>
        <p class="mt-4 text-center text-sm text-muted-foreground">
            No account?
            <router-link
                class="underline underline-offset-4 hover:text-foreground"
                :to="{ name: 'register' }"
            >
                Register
            </router-link>
        </p>
    </main>
</template>

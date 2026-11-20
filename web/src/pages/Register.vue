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
    <main class="mx-auto flex max-w-sm flex-col px-4 pb-16">
        <section class="flex flex-col items-center pt-16 text-center sm:pt-24">
            <h1 class="text-4xl font-bold tracking-tight">Register</h1>
            <p class="mt-3 max-w-xs text-balance text-sm text-muted-foreground">
                Create an account to host rooms with a custom slug.
            </p>
        </section>
        <section
            class="mt-8 rounded-2xl border border-border bg-card p-6 shadow-lg"
            aria-label="register"
        >
            <register-form @success="onSuccess" />
        </section>
        <p class="mt-4 text-center text-sm text-muted-foreground">
            Have an account?
            <router-link
                class="underline underline-offset-4 hover:text-foreground"
                :to="{ name: 'login' }"
            >
                Log in
            </router-link>
        </p>
    </main>
</template>

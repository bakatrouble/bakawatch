// Join-password form (PLAN §2.4, G10): shown when room:join is rejected // with password_required
or invalid_password. Emits the typed password so // the page can resend room:join with joinPassword
set. The password lives // in a local ref only and is cleared on submit: never stored, never in //
localStorage, never in the URL.
<script setup lang="ts">
    import UButton from '@nuxt/ui/components/Button.vue';
    import UInput from '@nuxt/ui/components/Input.vue';
    import { ref } from 'vue';

    const props = defineProps<{ invalid: boolean }>();

    const emit = defineEmits<(e: 'submit', password: string) => void>();

    const password = ref('');

    function onSubmit(): void {
        if (password.value === '') {
            return;
        }
        const value = password.value;
        password.value = '';
        emit('submit', value);
    }
</script>

<template>
    <form class="join-password-form" aria-label="room password" @submit.prevent="onSubmit">
        <p class="text-center text-sm text-gray-300">
            {{ props.invalid ? 'Wrong password, try again.' : 'This room needs a password.' }}
        </p>
        <u-input
            v-model="password"
            type="password"
            placeholder="Room password"
            aria-label="room password"
            autocomplete="current-password"
        />
        <u-button type="submit" :disabled="password === ''"> Join room </u-button>
    </form>
</template>

<style scoped>
    @reference "../../style.css";

    .join-password-form {
        @apply mx-auto flex w-full max-w-sm flex-col gap-2 p-4;
    }
</style>

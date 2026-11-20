// Shared login form: local login + OIDC button. Used by the /login page // and inside AuthModal. On
// success the parent decides what happens next // (page navigates, modal closes); the session
refresh // lives here. // // Nuxt UI: this form uses Nuxt UI components (UInput, // UButton, UAlert)
imported // explicitly from @nuxt/ui.
<script setup lang="ts">
    import UAlert from '@nuxt/ui/components/Alert.vue';
    import UButton from '@nuxt/ui/components/Button.vue';
    import UInput from '@nuxt/ui/components/Input.vue';
    import * as v from 'valibot';
    import { computed, ref } from 'vue';
    import { api } from '../../api';
    import { useLoginMutation } from '../../api/mutations';
    import { useSession } from '../../composables/useSession';

    const props = defineProps<{ idPrefix?: string }>();

    const emit = defineEmits<(e: 'success') => void>();

    const { fetchMe } = useSession();
    const loginMutation = useLoginMutation();

    const username = ref('');
    const password = ref('');
    const busy = ref(false);
    const error = ref('');

    const usernameId = computed(() => `${props.idPrefix ?? 'login'}-username`);
    const passwordId = computed(() => `${props.idPrefix ?? 'login'}-password`);

    const schema = v.object({
        username: v.pipe(v.string(), v.minLength(3, 'Username needs 3+ characters.')),
        password: v.pipe(v.string(), v.minLength(1, 'Password is required.')),
    });

    function onOidc(): void {
        api.auth.startOidcLogin();
    }

    async function onSubmit(): Promise<void> {
        const parsed = v.safeParse(schema, { username: username.value, password: password.value });
        if (!parsed.success) {
            error.value = parsed.issues.map((i) => i.message).join(' ');
            return;
        }
        busy.value = true;
        error.value = '';
        try {
            await loginMutation.mutateAsync(parsed.output);
            await fetchMe();
            emit('success');
        } catch (err) {
            error.value = err instanceof Error ? err.message : 'Login failed.';
        } finally {
            busy.value = false;
        }
    }
</script>

<template>
    <div>
        <form class="flex flex-col gap-3" @submit.prevent="onSubmit">
            <label class="field-label" :for="usernameId">
                Username
                <u-input v-model="username" :id="usernameId" type="text" autocomplete="username" />
            </label>
            <label class="field-label" :for="passwordId">
                Password
                <u-input
                    v-model="password"
                    :id="passwordId"
                    type="password"
                    autocomplete="current-password"
                />
            </label>
            <u-button class="mt-1 w-full" type="submit" :disabled="busy">
                {{ busy ? 'Logging in…' : 'Log in' }}
            </u-button>
        </form>
        <u-alert
            v-if="error !== ''"
            class="mt-3"
            color="error"
            variant="subtle"
            role="alert"
            :title="error"
        />
        <div class="login-form-divider">
            <span class="h-px flex-1 bg-border" />
            or
            <span class="h-px flex-1 bg-border" />
        </div>
        <u-button
            class="w-full"
            color="neutral"
            variant="subtle"
            type="button"
            :disabled="busy"
            @click="onOidc"
        >
            Continue with OIDC
        </u-button>
    </div>
</template>

<style scoped>
    @reference "../../style.css";

    .login-form-divider {
        @apply my-4 flex items-center gap-2 text-xs text-muted-foreground;
    }
</style>

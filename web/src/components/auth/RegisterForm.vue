// Shared registration form: local registration + OIDC button. Used by the // /register page and
inside AuthModal. On success the parent decides what // happens next (page navigates, modal closes);
the session refresh lives here.
<script setup lang="ts">
    import UButton from '@nuxt/ui/components/Button.vue';
    import UInput from '@nuxt/ui/components/Input.vue';
    import * as v from 'valibot';
    import { computed, ref } from 'vue';
    import { api } from '../../api';
    import { useRegisterMutation } from '../../api/mutations';
    import { usePasswordMinLength } from '../../composables/usePasswordMinLength';
    import { useSession } from '../../composables/useSession';

    const props = defineProps<{ idPrefix?: string }>();

    const emit = defineEmits<(e: 'success') => void>();

    const { fetchMe } = useSession();
    const registerMutation = useRegisterMutation();

    const username = ref('');
    const password = ref('');
    const busy = ref(false);
    const error = ref('');

    const usernameId = computed(() => `${props.idPrefix ?? 'register'}-username`);
    const passwordId = computed(() => `${props.idPrefix ?? 'register'}-password`);

    const minPassword = usePasswordMinLength();

    const schema = computed(() =>
        v.object({
            username: v.pipe(
                v.string(),
                v.minLength(3, 'Username needs 3–32 characters.'),
                v.maxLength(32, 'Username needs 3–32 characters.'),
                v.regex(/^[a-zA-Z0-9_.-]+$/, 'Username may use letters, digits, _ . -.'),
            ),
            password: v.pipe(
                v.string(),
                v.minLength(minPassword.value, `Password needs ${minPassword.value}+ characters.`),
            ),
        }),
    );

    function onOidc(): void {
        api.auth.startOidcLogin();
    }

    async function onSubmit(): Promise<void> {
        const parsed = v.safeParse(schema.value, {
            username: username.value,
            password: password.value,
        });
        if (!parsed.success) {
            error.value = parsed.issues.map((i) => i.message).join(' ');
            return;
        }
        busy.value = true;
        error.value = '';
        try {
            await registerMutation.mutateAsync(parsed.output);
            await fetchMe();
            emit('success');
        } catch (err) {
            error.value = err instanceof Error ? err.message : 'Registration failed.';
        } finally {
            busy.value = false;
        }
    }
</script>

<template>
    <div>
        <form class="flex flex-col gap-3" @submit.prevent="onSubmit">
            <label class="field-label" :for="usernameId">
                Username (3–32 chars, letters/digits/_ . -)
                <u-input
                    v-model="username"
                    class="input-tint"
                    :id="usernameId"
                    type="text"
                    autocomplete="username"
                />
            </label>
            <label class="field-label" :for="passwordId">
                Password (min {{ minPassword }} chars)
                <u-input
                    v-model="password"
                    class="input-tint"
                    :id="passwordId"
                    type="password"
                    autocomplete="new-password"
                />
            </label>
            <u-button class="mt-1 w-full" type="submit" :disabled="busy">
                {{ busy ? 'Registering…' : 'Register' }}
            </u-button>
        </form>
        <p v-if="error !== ''" class="mt-3 text-center text-sm text-red-400">{{ error }}</p>
        <div class="register-form-divider">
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

    .register-form-divider {
        @apply my-4 flex items-center gap-2 text-xs text-muted-foreground;
    }
</style>

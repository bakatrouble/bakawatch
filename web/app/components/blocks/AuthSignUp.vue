<script setup lang="ts">
    import * as v from 'valibot';
    import { computed, ref } from 'vue';
    import { api } from '@/api';
    import { useRegisterMutation } from '@/api/mutations';
    import { Alert } from '@/components/ui/alert';
    import { Button as UiButton } from '@/components/ui/button';
    import {
        Card,
        CardContent,
        CardDescription,
        CardHeader,
        CardTitle,
    } from '@/components/ui/card';
    import { Input as UiInput } from '@/components/ui/input';
    import { Label as UiLabel } from '@/components/ui/label';
    import { Separator } from '@/components/ui/separator';
    import { usePasswordMinLength } from '@/composables/usePasswordMinLength';
    import { useSession } from '@/composables/useSession';

    // Adjusted from the uipkge Vue auth-sign-up block for this app: username
    // accounts checked against the server's password policy, one OIDC provider,
    // and AuthModal owns the switch to log in. The card chrome is the block's
    // default layout. Removed: full name, email, confirm password, the terms gate,
    // GitHub/Google, and the sign-in footer.
    const props = withDefaults(
        defineProps<{
            title?: string;
            description?: string;
            idPrefix?: string;
        }>(),
        {
            title: 'Create your account',
            description: 'Start your 14-day free trial. No credit card required.',
            idPrefix: 'register',
        },
    );

    const emit = defineEmits<(e: 'success') => void>();

    const { fetchMe } = useSession();
    const registerMutation = useRegisterMutation();

    const username = ref('');
    const password = ref('');
    const busy = ref(false);
    const error = ref('');

    const usernameId = computed(() => `${props.idPrefix}-username`);
    const passwordId = computed(() => `${props.idPrefix}-password`);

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
    <card class="w-full">
        <card-header class="text-center">
            <card-title class="text-2xl">{{ title }}</card-title>
            <card-description>{{ description }}</card-description>
        </card-header>
        <card-content>
            <form class="space-y-4" @submit.prevent="onSubmit">
                <div class="grid gap-2">
                    <ui-label :for="usernameId"
                        >Username (3–32 chars, letters/digits/_ . -)</ui-label
                    >
                    <ui-input
                        :id="usernameId"
                        v-model="username"
                        class="input-tint"
                        name="username"
                        type="text"
                        autocomplete="username"
                    />
                </div>
                <div class="grid gap-2">
                    <ui-label :for="passwordId">Password (min {{ minPassword }} chars)</ui-label>
                    <ui-input
                        :id="passwordId"
                        v-model="password"
                        class="input-tint"
                        name="password"
                        type="password"
                        autocomplete="new-password"
                    />
                </div>
                <ui-button type="submit" class="w-full" :disabled="busy">
                    {{ busy ? 'Registering…' : 'Register' }}
                </ui-button>
            </form>

            <alert v-if="error !== ''" variant="destructive" class="mt-4" :title="error" />

            <div class="my-6 flex items-center gap-3">
                <separator class="flex-1" />
                <span class="text-muted-foreground text-xs uppercase">or continue with</span>
                <separator class="flex-1" />
            </div>
            <ui-button
                variant="outline"
                type="button"
                class="w-full"
                :disabled="busy"
                @click="onOidc"
            >
                Continue with OIDC
            </ui-button>
        </card-content>
    </card>
</template>

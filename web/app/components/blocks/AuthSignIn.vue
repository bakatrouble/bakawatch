<script setup lang="ts">
    import * as v from 'valibot';
    import { computed, ref } from 'vue';
    import { api } from '@/api';
    import { useLoginMutation } from '@/api/mutations';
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
    import { useSession } from '@/composables/useSession';

    // Adjusted from the uipkge Vue auth-sign-in block for this app: username
    // accounts, one OIDC provider, and AuthModal owns the switch to register. The
    // card chrome is the block's default layout. Removed: email, remember-me,
    // forgot-password, GitHub/Google, and the sign-up footer.
    const props = withDefaults(
        defineProps<{
            title?: string;
            description?: string;
            idPrefix?: string;
        }>(),
        {
            title: 'Welcome back',
            description: 'Sign in to your account to continue',
            idPrefix: 'login',
        },
    );

    const emit = defineEmits<(e: 'success') => void>();

    const { fetchMe } = useSession();
    const loginMutation = useLoginMutation();

    const username = ref('');
    const password = ref('');
    const busy = ref(false);
    const error = ref('');

    const usernameId = computed(() => `${props.idPrefix}-username`);
    const passwordId = computed(() => `${props.idPrefix}-password`);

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
    <card class="w-full">
        <card-header class="text-center">
            <card-title class="text-2xl">{{ title }}</card-title>
            <card-description>{{ description }}</card-description>
        </card-header>
        <card-content>
            <form class="space-y-4" @submit.prevent="onSubmit">
                <div class="grid gap-2">
                    <ui-label :for="usernameId">Username</ui-label>
                    <ui-input
                        :id="usernameId"
                        v-model="username"
                        name="username"
                        type="text"
                        autocomplete="username"
                    />
                </div>
                <div class="grid gap-2">
                    <ui-label :for="passwordId">Password</ui-label>
                    <ui-input
                        :id="passwordId"
                        v-model="password"
                        name="password"
                        type="password"
                        autocomplete="current-password"
                    />
                </div>
                <ui-button type="submit" class="w-full" :disabled="busy">
                    {{ busy ? 'Logging in…' : 'Log in' }}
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

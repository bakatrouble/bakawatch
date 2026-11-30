<script setup lang="ts">
    import * as v from 'valibot';
    import { ref } from 'vue';
    import { api } from '@/api';
    import { useLoginMutation } from '@/api/mutations';
    import { Alert } from '@/components/ui/alert';
    import { Button as UiButton } from '@/components/ui/button';
    import { DialogHeader, DialogTitle } from '@/components/ui/dialog';
    import { Input as UiInput } from '@/components/ui/input';
    import { Label as UiLabel } from '@/components/ui/label';
    import { Separator } from '@/components/ui/separator';
    import { useSession } from '@/composables/useSession';

    const emit = defineEmits<{
        success: [];
        switch: [];
    }>();

    const { fetchMe } = useSession();
    const loginMutation = useLoginMutation();

    const username = ref('');
    const password = ref('');
    const busy = ref(false);
    const error = ref('');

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
            error.value = err instanceof Error ? err.message : 'Sign in failed.';
        } finally {
            busy.value = false;
        }
    }
</script>

<template>
    <dialog-header>
        <dialog-title>Sign in</dialog-title>
    </dialog-header>
    <form class="space-y-4" @submit.prevent="onSubmit">
        <div class="grid gap-2">
            <ui-label for="signin-username">Username</ui-label>
            <ui-input
                id="signin-username"
                v-model="username"
                name="username"
                type="text"
                autocomplete="username"
                data-testid="auth-username-input"
            />
        </div>
        <div class="grid gap-2">
            <ui-label for="signin-password">Password</ui-label>
            <ui-input
                id="signin-password"
                v-model="password"
                name="password"
                type="password"
                autocomplete="current-password"
                data-testid="auth-password-input"
            />
        </div>
        <ui-button type="submit" class="w-full" :disabled="busy" data-testid="auth-submit">
            <template v-if="busy">Signing in...</template>
            <template v-else>Sign in</template>
        </ui-button>
    </form>

    <alert v-if="error !== ''" variant="destructive" class="mt-4" :title="error" />

    <div class="my-2 flex items-center gap-3">
        <separator class="flex-1" />
        <span class="text-xs text-muted-foreground uppercase">or continue with</span>
        <separator class="flex-1" />
    </div>
    <ui-button variant="outline" type="button" class="w-full" :disabled="busy" @click="onOidc">
        Continue with OIDC
    </ui-button>
    <div class="flex justify-center">
        <p class="text-sm text-muted-foreground">
            Don't have an account?
            <button
                type="button"
                class="font-medium text-foreground underline-offset-4 hover:underline"
                data-testid="auth-switch"
                @click="emit('switch')"
            >
                Sign up
            </button>
        </p>
    </div>
</template>

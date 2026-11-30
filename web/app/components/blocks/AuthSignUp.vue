<script setup lang="ts">
    import * as v from 'valibot';
    import { computed, ref } from 'vue';
    import { api } from '@/api';
    import { useRegisterMutation } from '@/api/mutations';
    import { Alert } from '@/components/ui/alert';
    import { Button as UiButton } from '@/components/ui/button';
    import { DialogHeader, DialogTitle } from '@/components/ui/dialog';
    import { Input as UiInput } from '@/components/ui/input';
    import { Label as UiLabel } from '@/components/ui/label';
    import { Separator } from '@/components/ui/separator';
    import { usePasswordMinLength } from '@/composables/usePasswordMinLength';
    import { useSession } from '@/composables/useSession';

    const emit = defineEmits<{
        success: [];
        switch: [];
    }>();

    const { fetchMe } = useSession();
    const registerMutation = useRegisterMutation();

    const username = ref('');
    const password = ref('');
    const busy = ref(false);
    const error = ref('');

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
            error.value = err instanceof Error ? err.message : 'Sign up failed.';
        } finally {
            busy.value = false;
        }
    }
</script>

<template>
    <dialog-header>
        <dialog-title>Sign up</dialog-title>
    </dialog-header>
    <form class="space-y-4" @submit.prevent="onSubmit">
        <div class="grid gap-2">
            <ui-label for="signup-username">Username (3–32 chars, letters/digits/_ . -)</ui-label>
            <ui-input
                id="signup-username"
                v-model="username"
                class="input-tint"
                name="username"
                type="text"
                autocomplete="username"
                data-testid="auth-username-input"
            />
        </div>
        <div class="grid gap-2">
            <ui-label for="signup-password">Password (min{{ minPassword }} chars)</ui-label>
            <ui-input
                id="signup-password"
                v-model="password"
                class="input-tint"
                name="password"
                type="password"
                autocomplete="new-password"
                data-testid="auth-password-input"
            />
        </div>
        <ui-button type="submit" class="w-full" :disabled="busy" data-testid="auth-submit">
            <template v-if="busy">Signing up...</template>
            <template v-else>Sign up</template>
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
            Already have an account?
            <button
                type="button"
                class="font-medium text-foreground underline-offset-4 hover:underline"
                data-testid="auth-switch"
                @click="emit('switch')"
            >
                Sign in
            </button>
        </p>
    </div>
</template>

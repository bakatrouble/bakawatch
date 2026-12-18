<script setup lang="ts">
import { api } from '@bakawatch/api/index.ts';
import { useLoginMutation } from '@bakawatch/api/mutations.ts';
import { useSession } from '@bakawatch/core/composables/useSession.ts';
import { guardedAsync } from '@bakawatch/shared/utils/guard.ts';
import { UiAlert } from '@bakawatch/ui/components/alert/index.ts';
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import { DialogHeader, DialogTitle } from '@bakawatch/ui/components/dialog/index.ts';
import { UiInput } from '@bakawatch/ui/components/input/index.ts';
import { UiLabel } from '@bakawatch/ui/components/label/index.ts';
import { UiSeparator } from '@bakawatch/ui/components/separator/index.ts';
import * as valibot from 'valibot';
import { ref } from 'vue';

import { refreshSessionAfterAction } from '../../composables/refreshSessionAfterAction';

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

const schema = valibot.object({
    password: valibot.pipe(valibot.string(), valibot.minLength(1, 'Password is required.')),
    username: valibot.pipe(valibot.string(), valibot.minLength(3, 'Username needs 3+ characters.')),
});

function onOidc(): void {
    api.auth.startOidcLogin();
}

async function submitCredentials(output: { password: string; username: string }): Promise<void> {
    busy.value = true;
    error.value = '';
    await guardedAsync(
        async () => {
            await loginMutation.mutateAsync(output);
            await refreshSessionAfterAction(fetchMe);
            emit('success');
        },
        (error_) => {
            error.value = error_ instanceof Error ? error_.message : 'Sign in failed.';
        },
    );
    busy.value = false;
}

async function onSubmit(): Promise<void> {
    const parsed = valibot.safeParse(schema, {
        password: password.value,
        username: username.value,
    });
    if (!parsed.success) {
        error.value = parsed.issues.map((issue) => issue.message).join(' ');
        return;
    }
    await submitCredentials(parsed.output);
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

    <ui-alert v-if="error !== ''" variant="destructive" class="mt-4" :title="error" />

    <div class="my-2 flex items-center gap-3">
        <ui-separator class="flex-1" />
        <span class="text-xs text-muted-foreground uppercase">or continue with</span>
        <ui-separator class="flex-1" />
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

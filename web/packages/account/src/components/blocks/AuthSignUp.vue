<script setup lang="ts">
import { api } from '@bakawatch/api/index.ts';
import { useRegisterMutation } from '@bakawatch/api/mutations.ts';
import { useSession } from '@bakawatch/core/composables/useSession.ts';
import { guardedAsync } from '@bakawatch/shared/utils/guard.ts';
import { UiAlert } from '@bakawatch/ui/components/alert/index.ts';
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import { DialogHeader, DialogTitle } from '@bakawatch/ui/components/dialog/index.ts';
import { UiInput } from '@bakawatch/ui/components/input/index.ts';
import { UiLabel } from '@bakawatch/ui/components/label/index.ts';
import { UiSeparator } from '@bakawatch/ui/components/separator/index.ts';
import * as valibot from 'valibot';
import { computed, ref } from 'vue';

import { refreshSessionAfterAction } from '../../composables/refreshSessionAfterAction';
import { usePasswordMinLength } from '../../composables/usePasswordMinLength';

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
    valibot.object({
        password: valibot.pipe(
            valibot.string(),
            valibot.minLength(
                minPassword.value,
                `Password needs ${minPassword.value}+ characters.`,
            ),
        ),
        username: valibot.pipe(
            valibot.string(),
            valibot.minLength(3, 'Username needs 3–32 characters.'),
            valibot.maxLength(32, 'Username needs 3–32 characters.'),
            valibot.regex(/^[a-zA-Z0-9_.-]+$/, 'Username may use letters, digits, _ . -.'),
        ),
    }),
);

function onOidc(): void {
    api.auth.startOidcLogin();
}

async function submitCredentials(output: { password: string; username: string }): Promise<void> {
    busy.value = true;
    error.value = '';
    await guardedAsync(
        async () => {
            await registerMutation.mutateAsync(output);
            await refreshSessionAfterAction(fetchMe);
            emit('success');
        },
        (error_) => {
            error.value = error_ instanceof Error ? error_.message : 'Sign up failed.';
        },
    );
    busy.value = false;
}

async function onSubmit(): Promise<void> {
    const parsed = valibot.safeParse(schema.value, {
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

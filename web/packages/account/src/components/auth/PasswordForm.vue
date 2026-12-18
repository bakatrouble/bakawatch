// Password add/change form: current password shown only when a // password is already set; minimum
// length from a shared constant.
<script setup lang="ts">
import { useChangePasswordMutation } from '@bakawatch/api/mutations.ts';
import { guardedAsync } from '@bakawatch/shared/utils/guard.ts';
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import { UiInput } from '@bakawatch/ui/components/input/index.ts';
import * as valibot from 'valibot';
import { computed, ref } from 'vue';

import { usePasswordMinLength } from '../../composables/usePasswordMinLength';

const { hasPassword } = defineProps<{ hasPassword: boolean }>();

const emit = defineEmits<(e: 'saved') => void>();

const changePasswordMutation = useChangePasswordMutation();

const currentPassword = ref('');
const newPassword = ref('');
const confirmPassword = ref('');
const busy = ref(false);
const errorMessage = ref('');
const done = ref('');

const minPassword = usePasswordMinLength();

const schema = computed(() =>
    valibot.object({
        currentPassword: hasPassword
            ? valibot.pipe(valibot.string(), valibot.minLength(1, 'Current password is required.'))
            : valibot.string(),
        newPassword: valibot.pipe(
            valibot.string(),
            valibot.minLength(minPassword.value, `At least ${minPassword.value} characters.`),
        ),
    }),
);

function validateForm(): boolean {
    if (newPassword.value !== confirmPassword.value) {
        errorMessage.value = 'New passwords do not match.';
        return false;
    }
    const parsed = valibot.safeParse(schema.value, {
        currentPassword: currentPassword.value,
        newPassword: newPassword.value,
    });
    if (!parsed.success) {
        errorMessage.value = parsed.issues.map((i) => i.message).join(' ');
        return false;
    }
    return true;
}

async function submitChange(): Promise<void> {
    await guardedAsync(
        async () => {
            await changePasswordMutation.mutateAsync({
                currentPassword: hasPassword ? currentPassword.value : undefined,
                newPassword: newPassword.value,
            });
            done.value = hasPassword ? 'Password changed.' : 'Password added.';
            currentPassword.value = '';
            newPassword.value = '';
            confirmPassword.value = '';
            emit('saved');
        },
        (error) => {
            errorMessage.value = error instanceof Error ? error.message : 'Password change failed.';
        },
    );
    busy.value = false;
}

async function onSubmit(): Promise<void> {
    busy.value = true;
    errorMessage.value = '';
    done.value = '';
    if (!validateForm()) {
        busy.value = false;
        return;
    }
    await submitChange();
}
</script>

<template>
    <section class="panel-card">
        <h2 class="text-lg font-semibold">
            {{ hasPassword ? 'Change password' : 'Add password' }}
        </h2>
        <form class="password-form" @submit.prevent="onSubmit">
            <label v-if="hasPassword" class="field-stack text-sm" for="account-current">
                Current password
                <ui-input
                    v-model="currentPassword"
                    class="input-tint"
                    id="account-current"
                    type="password"
                    autocomplete="current-password"
                    data-testid="account-password-current"
                />
            </label>
            <label class="field-stack text-sm" for="account-new">
                New password (min{{ minPassword }} chars)
                <ui-input
                    v-model="newPassword"
                    class="input-tint"
                    id="account-new"
                    type="password"
                    autocomplete="new-password"
                    data-testid="account-password-new"
                />
            </label>
            <label class="field-stack text-sm" for="account-confirm">
                Confirm new password
                <ui-input
                    v-model="confirmPassword"
                    class="input-tint"
                    id="account-confirm"
                    type="password"
                    autocomplete="new-password"
                    data-testid="account-password-confirm"
                />
            </label>
            <ui-button
                class="mt-1 self-start"
                type="submit"
                :disabled="busy"
                data-testid="account-password-submit"
            >
                {{ busy ? 'Saving...' : hasPassword ? 'Change password' : 'Add password' }}
            </ui-button>
        </form>
        <p v-if="errorMessage !== ''" class="mt-3 text-sm text-red-400">{{ errorMessage }}</p>
        <p v-if="done !== ''" class="mt-3 text-sm text-green-400">{{ done }}</p>
    </section>
</template>

<style scoped>
@reference "@bakawatch/ui/style.css";

.password-form {
    @apply mt-3 flex max-w-sm flex-col gap-3;
}
</style>

// Password add/change form: current password shown only when a // password is already set; minimum
length from a shared constant.
<script setup lang="ts">
    import * as v from 'valibot';
    import { computed, ref } from 'vue';
    import { Button as UiButton } from '@/components/ui/button';
    import { Input as UiInput } from '@/components/ui/input';
    import { useChangePasswordMutation } from '../../api/mutations';
    import { usePasswordMinLength } from '../../composables/usePasswordMinLength';

    const props = defineProps<{ hasPassword: boolean }>();

    const emit = defineEmits<(e: 'saved') => void>();

    const changePasswordMutation = useChangePasswordMutation();

    const currentPassword = ref('');
    const newPassword = ref('');
    const confirmPassword = ref('');
    const busy = ref(false);
    const error = ref('');
    const done = ref('');

    const minPassword = usePasswordMinLength();

    const schema = computed(() =>
        v.object({
            currentPassword: props.hasPassword
                ? v.pipe(v.string(), v.minLength(1, 'Current password is required.'))
                : v.string(),
            newPassword: v.pipe(
                v.string(),
                v.minLength(minPassword.value, `At least ${minPassword.value} characters.`),
            ),
        }),
    );

    async function onSubmit(): Promise<void> {
        busy.value = true;
        error.value = '';
        done.value = '';
        if (newPassword.value !== confirmPassword.value) {
            error.value = 'New passwords do not match.';
            busy.value = false;
            return;
        }
        const parsed = v.safeParse(schema.value, {
            currentPassword: currentPassword.value,
            newPassword: newPassword.value,
        });
        if (!parsed.success) {
            error.value = parsed.issues.map((i) => i.message).join(' ');
            busy.value = false;
            return;
        }
        try {
            await changePasswordMutation.mutateAsync({
                currentPassword: props.hasPassword ? currentPassword.value : undefined,
                newPassword: newPassword.value,
            });
            done.value = props.hasPassword ? 'Password changed.' : 'Password added.';
            currentPassword.value = '';
            newPassword.value = '';
            confirmPassword.value = '';
            emit('saved');
        } catch (err) {
            error.value = err instanceof Error ? err.message : 'Password change failed.';
        } finally {
            busy.value = false;
        }
    }
</script>

<template>
    <section class="panel-card">
        <h2 class="text-lg font-semibold">
            {{ props.hasPassword ? 'Change password' : 'Add password' }}
        </h2>
        <form class="password-form" @submit.prevent="onSubmit">
            <label v-if="props.hasPassword" class="field-stack text-sm" for="account-current">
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
                {{ busy ? 'Saving…' : props.hasPassword ? 'Change password' : 'Add password' }}
            </ui-button>
        </form>
        <p v-if="error !== ''" class="mt-3 text-sm text-red-400">{{ error }}</p>
        <p v-if="done !== ''" class="mt-3 text-sm text-green-400">{{ done }}</p>
    </section>
</template>

<style scoped>
    @reference "../../style.css";

    .password-form {
        @apply mt-3 flex max-w-sm flex-col gap-3;
    }
</style>

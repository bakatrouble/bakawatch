// Password add/change form (PLAN §2.10): current password shown only when a // password is already
set; minimum length from a shared constant.
<script setup lang="ts">
    import UButton from '@nuxt/ui/components/Button.vue';
    import UInput from '@nuxt/ui/components/Input.vue';
    import * as v from 'valibot';
    import { computed, ref } from 'vue';
    import { useChangePasswordMutation } from '../../api/mutations';
    import { PASSWORD_MIN_LENGTH } from '../../constants';

    const props = defineProps<{ hasPassword: boolean }>();

    const emit = defineEmits<(e: 'saved') => void>();

    const changePasswordMutation = useChangePasswordMutation();

    const currentPassword = ref('');
    const newPassword = ref('');
    const confirmPassword = ref('');
    const busy = ref(false);
    const error = ref('');
    const done = ref('');

    const schema = computed(() =>
        v.object({
            currentPassword: props.hasPassword
                ? v.pipe(v.string(), v.minLength(1, 'Current password is required.'))
                : v.string(),
            newPassword: v.pipe(
                v.string(),
                v.minLength(PASSWORD_MIN_LENGTH, `At least ${PASSWORD_MIN_LENGTH} characters.`),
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
    <section class="rounded-2xl border border-border bg-card p-6 shadow-lg">
        <h2 class="text-lg font-semibold">
            {{ props.hasPassword ? 'Change password' : 'Add password' }}
        </h2>
        <form class="mt-3 flex max-w-sm flex-col gap-3" @submit.prevent="onSubmit">
            <label
                v-if="props.hasPassword"
                class="flex flex-col gap-1.5 text-sm"
                for="account-current"
            >
                Current password
                <u-input
                    v-model="currentPassword"
                    class="rounded-xl border-border bg-black/40"
                    id="account-current"
                    type="password"
                    autocomplete="current-password"
                />
            </label>
            <label class="flex flex-col gap-1.5 text-sm" for="account-new">
                New password (min {{ PASSWORD_MIN_LENGTH }} chars)
                <u-input
                    v-model="newPassword"
                    class="rounded-xl border-border bg-black/40"
                    id="account-new"
                    type="password"
                    autocomplete="new-password"
                />
            </label>
            <label class="flex flex-col gap-1.5 text-sm" for="account-confirm">
                Confirm new password
                <u-input
                    v-model="confirmPassword"
                    class="rounded-xl border-border bg-black/40"
                    id="account-confirm"
                    type="password"
                    autocomplete="new-password"
                />
            </label>
            <u-button class="mt-1 self-start" type="submit" :disabled="busy">
                {{ busy ? 'Saving…' : props.hasPassword ? 'Change password' : 'Add password' }}
            </u-button>
        </form>
        <p v-if="error !== ''" class="mt-3 text-sm text-red-400">{{ error }}</p>
        <p v-if="done !== ''" class="mt-3 text-sm text-green-400">{{ done }}</p>
    </section>
</template>

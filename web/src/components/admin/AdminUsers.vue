// Admin users table: role and disabled toggles.
<script setup lang="ts">
    import UCheckbox from '@nuxt/ui/components/Checkbox.vue';
    import USelect from '@nuxt/ui/components/Select.vue';
    import { computed, ref } from 'vue';
    import type { AdminUser } from '../../api';
    import { useUpdateUserMutation } from '../../api/mutations';
    import { useAdminUsersQuery } from '../../api/queries';

    const usersQuery = useAdminUsersQuery();
    const updateUserMutation = useUpdateUserMutation();

    const users = computed<AdminUser[]>(() => usersQuery.data.value ?? []);
    // Query (load) errors surface from the wrapper unchanged; mutation
    // (update) errors stay in the local ref, cleared on each attempt.
    const updateError = ref('');
    const error = computed(() => {
        if (updateError.value !== '') {
            return updateError.value;
        }
        const queryError = usersQuery.error.value;
        if (queryError === null) {
            return '';
        }
        return queryError instanceof Error ? queryError.message : 'Could not load users.';
    });
    const busyUid = ref('');

    async function onUpdate(
        user: AdminUser,
        patch: { siteRole?: 'user' | 'admin'; disabled?: boolean },
    ): Promise<void> {
        busyUid.value = user.uid;
        updateError.value = '';
        try {
            await updateUserMutation.mutateAsync({ uid: user.uid, patch });
        } catch (err) {
            updateError.value = err instanceof Error ? err.message : 'Update failed.';
        } finally {
            busyUid.value = '';
        }
    }

    const roleItems = [
        { label: 'user', value: 'user' },
        { label: 'admin', value: 'admin' },
    ];

    // `linkedAt` is unix seconds as stored; show the local date.
    function linkedAtLabel(linkedAt: string): string {
        const seconds = Number(linkedAt);
        return Number.isFinite(seconds) ? new Date(seconds * 1000).toLocaleDateString() : linkedAt;
    }

    function onRoleSelect(user: AdminUser, value: unknown): void {
        if (value === 'user' || value === 'admin') {
            void onUpdate(user, { siteRole: value });
        }
    }
</script>

<template>
    <section class="panel-card">
        <h2 class="text-lg font-semibold">Users</h2>
        <p v-if="error !== ''" class="form-error">{{ error }}</p>
        <table class="mt-2 w-full text-left text-sm">
            <thead>
                <tr class="text-muted-foreground">
                    <th class="py-1 font-medium" scope="col">Username</th>
                    <th class="py-1 font-medium" scope="col">Methods</th>
                    <th class="py-1 font-medium" scope="col">Linked</th>
                    <th class="py-1 font-medium" scope="col">Role</th>
                    <th class="py-1 font-medium" scope="col">Disabled</th>
                </tr>
            </thead>
            <tbody>
                <tr v-for="user in users" :key="user.uid" class="border-t border-border">
                    <td class="py-1">{{ user.username }}</td>
                    <td class="py-1 text-muted-foreground">{{ user.loginMethods.join(', ') }}</td>
                    <td class="py-1 text-muted-foreground">
                        <template v-for="link in user.identities" :key="link.provider">
                            <div>{{ link.provider }}: {{ linkedAtLabel(link.linkedAt) }}</div>
                        </template>
                    </td>
                    <td class="py-1">
                        <u-select
                            :model-value="user.role"
                            :items="roleItems"
                            class="input-tint"
                            :disabled="busyUid === user.uid"
                            :aria-label="`role for ${user.username}`"
                            placeholder="role"
                            @update:model-value="onRoleSelect(user, $event)"
                        />
                    </td>
                    <td class="py-1">
                        <u-checkbox
                            :model-value="user.disabled"
                            :disabled="busyUid === user.uid"
                            :aria-label="`disabled for ${user.username}`"
                            @update:model-value="onUpdate(user, { disabled: $event === true })"
                        />
                    </td>
                </tr>
            </tbody>
        </table>
    </section>
</template>

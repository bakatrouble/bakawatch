// Admin users table: role and disabled toggles.
<script setup lang="ts">
    import { computed, ref } from 'vue';
    import { Checkbox } from '@/components/ui/checkbox';
    import {
        SelectContent,
        SelectItem,
        SelectTrigger,
        SelectValue,
        Select as UiSelect,
    } from '@/components/ui/select';
    import type { AdminUser } from '../../api';
    import { useUpdateUserMutation } from '../../api/mutations';
    import { useAdminUsersQuery } from '../../api/queries';
    import { formatInstantDate } from '../../utils/instant';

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

    // `linkedAt` is an RFC 3339 instant; show its local date.
    function linkedAtLabel(linkedAt: string): string {
        return formatInstantDate(linkedAt);
    }

    function onRoleSelect(user: AdminUser, value: unknown): void {
        if (value === 'user' || value === 'admin') {
            void onUpdate(user, { siteRole: value });
        }
    }
</script>

<template>
    <section class="panel-card">
        <h2 class="text-lg font-semibold" data-testid="admin-users-heading">Users</h2>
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
                <tr
                    v-for="user in users"
                    :key="user.uid"
                    class="border-t border-border"
                    :data-testid="`admin-user-${user.username}`"
                >
                    <td class="py-1">{{ user.username }}</td>
                    <td class="py-1 text-muted-foreground">{{ user.loginMethods.join(', ') }}</td>
                    <td class="py-1 text-muted-foreground">
                        <template v-for="link in user.identities" :key="link.provider">
                            <div>{{ link.provider }}:{{ linkedAtLabel(link.linkedAt) }}</div>
                        </template>
                    </td>
                    <td class="py-1">
                        <ui-select
                            :model-value="user.role"
                            @update:model-value="onRoleSelect(user, $event)"
                        >
                            <select-trigger
                                class="input-tint"
                                :disabled="busyUid === user.uid"
                                :aria-label="`role for ${user.username}`"
                                :data-testid="`admin-role-${user.username}`"
                            >
                                <select-value placeholder="role" />
                            </select-trigger>
                            <select-content>
                                <select-item value="user">user</select-item>
                                <select-item value="admin" data-testid="admin-role-option-admin">
                                    admin
                                </select-item>
                            </select-content>
                        </ui-select>
                    </td>
                    <td class="py-1">
                        <label :for="`admin-disabled-${user.uid}`" class="sr-only">
                            disabled for{{ user.username }}
                        </label>
                        <checkbox
                            :id="`admin-disabled-${user.uid}`"
                            :model-value="user.disabled"
                            :data-testid="`admin-disabled-${user.username}`"
                            :disabled="busyUid === user.uid"
                            @update:model-value="onUpdate(user, { disabled: $event === true })"
                        />
                    </td>
                </tr>
            </tbody>
        </table>
    </section>
</template>

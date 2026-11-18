// Admin users table (PLAN §2.10): role and disabled toggles.
<script setup lang="ts">
  import { computed, ref } from 'vue'
  import { Checkbox as UiCheckbox } from '@/components/ui/checkbox'
  import {
    Select as UiSelect,
    SelectContent as UiSelectContent,
    SelectItem as UiSelectItem,
    SelectTrigger as UiSelectTrigger,
    SelectValue as UiSelectValue,
  } from '@/components/ui/select'
  import {
    Table as UiTable,
    TableBody as UiTableBody,
    TableCell as UiTableCell,
    TableHead as UiTableHead,
    TableHeader as UiTableHeader,
    TableRow as UiTableRow,
  } from '@/components/ui/table'
  import type { AdminUser } from '../api'
  import { useUpdateUserMutation } from '../api/mutations'
  import { useAdminUsersQuery } from '../api/queries'

  const usersQuery = useAdminUsersQuery()
  const updateUserMutation = useUpdateUserMutation()

  const users = computed<AdminUser[]>(() => usersQuery.data.value ?? [])
  // Query (load) errors surface from the wrapper unchanged; mutation
  // (update) errors stay in the local ref, cleared on each attempt.
  const updateError = ref('')
  const error = computed(() => {
    if (updateError.value !== '') {
      return updateError.value
    }
    const queryError = usersQuery.error.value
    if (queryError === null) {
      return ''
    }
    return queryError instanceof Error ? queryError.message : 'Could not load users.'
  })
  const busyUid = ref('')

  async function onUpdate(
    user: AdminUser,
    patch: { siteRole?: 'user' | 'admin'; disabled?: boolean },
  ): Promise<void> {
    busyUid.value = user.uid
    updateError.value = ''
    try {
      await updateUserMutation.mutateAsync({ uid: user.uid, patch })
    } catch (err) {
      updateError.value = err instanceof Error ? err.message : 'Update failed.'
    } finally {
      busyUid.value = ''
    }
  }

  function onRoleSelect(user: AdminUser, value: unknown): void {
    if (value === 'user' || value === 'admin') {
      void onUpdate(user, { siteRole: value })
    }
  }
</script>

<template>
  <section class="rounded-2xl border border-border bg-card p-6 shadow-lg">
    <h2 class="text-lg font-semibold">Users</h2>
    <p v-if="error !== ''" class="mt-2 text-sm text-red-400">{{ error }}</p>
    <ui-table class="mt-2 w-full text-left text-sm">
      <ui-table-header>
        <ui-table-row class="text-muted-foreground">
          <ui-table-head class="py-1">Username</ui-table-head>
          <ui-table-head class="py-1">Methods</ui-table-head>
          <ui-table-head class="py-1">Role</ui-table-head>
          <ui-table-head class="py-1">Disabled</ui-table-head>
        </ui-table-row>
      </ui-table-header>
      <ui-table-body>
        <ui-table-row v-for="user in users" :key="user.uid" class="border-t border-border">
          <ui-table-cell class="py-1">{{ user.username }}</ui-table-cell>
          <ui-table-cell class="py-1 text-muted-foreground">{{
            user.loginMethods.join(', ')
          }}</ui-table-cell>
          <ui-table-cell class="py-1">
            <ui-select
              :model-value="user.role"
              :disabled="busyUid === user.uid"
              @update:model-value="onRoleSelect(user, $event)"
            >
              <ui-select-trigger
                class="rounded-xl border-border bg-black/40"
                :aria-label="`role for ${user.username}`"
              >
                <ui-select-value placeholder="role" />
              </ui-select-trigger>
              <ui-select-content>
                <ui-select-item value="user">user</ui-select-item>
                <ui-select-item value="admin">admin</ui-select-item>
              </ui-select-content>
            </ui-select>
          </ui-table-cell>
          <ui-table-cell class="py-1">
            <ui-checkbox
              :model-value="user.disabled"
              :disabled="busyUid === user.uid"
              :aria-label="`disabled for ${user.username}`"
              @update:model-value="onUpdate(user, { disabled: $event === true })"
            />
          </ui-table-cell>
        </ui-table-row>
      </ui-table-body>
    </ui-table>
  </section>
</template>

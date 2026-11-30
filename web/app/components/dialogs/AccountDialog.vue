// Account dialog: read-only username, editable // display name (POST /api/account/display-name),
OIDC link/unlink, add or // change password, delete account (DELETE /api/account), logout. Mounted
// once in App.vue; opened from the header Profile item or /account route.
<script setup lang="ts">
    import { computed, ref, watch } from 'vue';
    import { useRouter } from 'vue-router';
    import { Button as UiButton } from '@/components/ui/button';
    import {
        DialogContent,
        DialogDescription,
        DialogHeader,
        DialogTitle,
        Dialog as UiDialog,
    } from '@/components/ui/dialog';
    import { Input as UiInput } from '@/components/ui/input';
    import { ApiError, api } from '../../api';
    import {
        useDeleteAccountMutation,
        useLogoutMutation,
        useSetDisplayNameMutation,
        useUnlinkOidcMutation,
    } from '../../api/mutations';
    import { useSession } from '../../composables/useSession';
    import PasswordForm from '../auth/PasswordForm.vue';

    const props = defineProps<{ open: boolean }>();
    const emit = defineEmits<(event: 'update:open', value: boolean) => void>();

    const router = useRouter();
    const { session, fetchMe } = useSession();
    const logoutMutation = useLogoutMutation();
    const unlinkOidcMutation = useUnlinkOidcMutation();
    const displayNameMutation = useSetDisplayNameMutation();
    const deleteAccountMutation = useDeleteAccountMutation();

    const error = ref('');
    const busy = ref(false);

    const displayDraft = ref('');
    const displayError = ref('');
    const displayDone = ref('');
    const displayBusy = ref(false);

    const confirmOpen = ref(false);
    const typedName = ref('');
    const deletePassword = ref('');
    const deleteError = ref('');
    const deleteRooms = ref<string[]>([]);
    const deleteBusy = ref(false);

    const isOpen = computed({
        get: () => props.open,
        set: (value: boolean) => emit('update:open', value),
    });

    function onOpenChange(next: boolean): void {
        emit('update:open', next);
    }

    function close(): void {
        emit('update:open', false);
    }

    // The password form shows when the account has a local password
    // (change) or when adding one is allowed: /api/me reports 'local' in
    // loginMethods exactly when a password is set, so any logged-in user
    // without it is an OIDC-only account that may add one.
    const showPasswordForm = computed(
        () => session.value.hasPassword || !session.value.loginMethods.includes('local'),
    );

    // GET /api/auth/oidc/link answers 302 to the IdP, so linking is a
    // plain navigation; the link callback answers JSON (no redirect), so
    // the user returns to the app manually.
    function onLink(): void {
        error.value = '';
        api.auth.startOidcLink();
    }

    async function onUnlink(): Promise<void> {
        busy.value = true;
        error.value = '';
        try {
            // /api/me lists 'local' exactly when a password is set, so the OIDC
            // provider is the first other login method (default 'oidc').
            const provider = session.value.loginMethods.find((m) => m !== 'local') ?? 'oidc';
            await unlinkOidcMutation.mutateAsync(provider);
            await fetchMe();
        } catch (err) {
            error.value = err instanceof Error ? err.message : 'Unlink failed.';
        } finally {
            busy.value = false;
        }
    }

    async function onLogout(): Promise<void> {
        busy.value = true;
        error.value = '';
        try {
            await logoutMutation.mutateAsync();
            await fetchMe();
            close();
            await router.push('/');
        } catch (err) {
            error.value = err instanceof Error ? err.message : 'Logout failed.';
        } finally {
            busy.value = false;
        }
    }

    async function onSaveDisplayName(): Promise<void> {
        displayBusy.value = true;
        displayError.value = '';
        displayDone.value = '';
        try {
            const saved = await displayNameMutation.mutateAsync(
                displayDraft.value.trim() === '' ? null : displayDraft.value,
            );
            displayDraft.value = saved ?? '';
            displayDone.value = saved === null ? 'Display name cleared.' : 'Display name saved.';
            await fetchMe();
        } catch (err) {
            displayError.value = err instanceof Error ? err.message : 'Save failed.';
        } finally {
            displayBusy.value = false;
        }
    }

    function openConfirm(): void {
        deleteError.value = '';
        deleteRooms.value = [];
        typedName.value = '';
        deletePassword.value = '';
        confirmOpen.value = true;
    }

    async function onDelete(): Promise<void> {
        deleteBusy.value = true;
        deleteError.value = '';
        deleteRooms.value = [];
        const expected = session.value.username ?? '';
        if (typedName.value.trim().toLowerCase() !== expected.toLowerCase()) {
            deleteError.value = 'Type your username to confirm.';
            deleteBusy.value = false;
            return;
        }
        try {
            await deleteAccountMutation.mutateAsync({
                ...(session.value.hasPassword ? { currentPassword: deletePassword.value } : {}),
                typedUsername: typedName.value.trim(),
            });
            confirmOpen.value = false;
            close();
            await fetchMe();
            await router.push('/');
        } catch (err) {
            if (err instanceof ApiError && err.code === 'owned-rooms') {
                const rooms = (err as ApiError & { rooms?: string[] }).rooms ?? [];
                deleteRooms.value = rooms;
                deleteError.value =
                    rooms.length > 0
                        ? `Delete or transfer your rooms first: ${rooms.join(', ')}.`
                        : 'Delete or transfer your rooms first.';
            } else {
                deleteError.value = err instanceof Error ? err.message : 'Delete failed.';
            }
        } finally {
            deleteBusy.value = false;
        }
    }

    // The dialog mounts once in App.vue, so session data is refreshed on
    // every open rather than on mount.
    watch(
        () => props.open,
        (isOpenNow) => {
            if (isOpenNow) {
                error.value = '';
                displayError.value = '';
                displayDone.value = '';
                void fetchMe().then(() => {
                    displayDraft.value = session.value.displayName ?? '';
                });
            }
        },
    );
</script>

<template>
    <ui-dialog :open="isOpen" @update:open="onOpenChange">
        <dialog-content data-testid="account-dialog">
            <dialog-header>
                <dialog-title>Account</dialog-title>
                <dialog-description>
                    Manage your profile, login methods, and password.
                </dialog-description>
            </dialog-header>
            <div class="flex flex-col gap-4 text-sm">
                <p v-if="error !== ''" class="text-sm text-red-400">{{ error }}</p>
                <section aria-label="profile">
                    <p>Username:{{ session.username }}</p>
                    <p class="mt-1 text-muted-foreground">Role:{{ session.role }}</p>
                    <p class="mt-1 text-muted-foreground">
                        Login methods:{{ session.loginMethods.join(', ') || 'none' }}
                    </p>
                    <form class="account-display-form" @submit.prevent="onSaveDisplayName">
                        <label class="field-stack" for="account-display-name">
                            Display name
                            <ui-input
                                id="account-display-name"
                                v-model="displayDraft"
                                data-testid="account-display-name"
                                class="input-tint"
                                maxlength="64"
                                placeholder="Optional display name"
                                autocomplete="nickname"
                            />
                        </label>
                        <div class="row-2">
                            <ui-button
                                type="submit"
                                variant="secondary"
                                :disabled="displayBusy"
                                data-testid="account-save-name"
                            >
                                {{ displayBusy ? 'Saving…' : 'Save' }}
                            </ui-button>
                            <span v-if="displayDone !== ''" class="text-xs text-green-400">
                                {{ displayDone }}
                            </span>
                        </div>
                    </form>
                    <p v-if="displayError !== ''" class="mt-1 text-sm text-red-400">
                        {{ displayError }}
                    </p>
                    <div class="mt-4 flex flex-wrap gap-2">
                        <ui-button
                            variant="secondary"
                            type="button"
                            :disabled="busy"
                            @click="onLink"
                        >
                            Link OIDC
                        </ui-button>
                        <ui-button
                            variant="secondary"
                            type="button"
                            :disabled="busy"
                            @click="onUnlink"
                        >
                            Unlink OIDC
                        </ui-button>
                        <ui-button
                            variant="secondary"
                            type="button"
                            data-testid="account-logout"
                            @click="onLogout"
                        >
                            Log out
                        </ui-button>
                        <ui-button
                            variant="secondary"
                            type="button"
                            :disabled="busy"
                            data-testid="account-delete-open"
                            @click="openConfirm"
                        >
                            Delete account
                        </ui-button>
                    </div>
                </section>
                <password-form
                    v-if="showPasswordForm"
                    :has-password="session.hasPassword"
                    @saved="fetchMe"
                />
            </div>
        </dialog-content>
    </ui-dialog>
    <ui-dialog :open="confirmOpen" @update:open="(next: boolean) => (confirmOpen = next)">
        <dialog-content data-testid="account-delete-dialog">
            <dialog-header>
                <dialog-title>Delete account</dialog-title>
                <dialog-description>
                    Delete{{ session.username ?? 'this account' }}? This cannot be undone.
                </dialog-description>
            </dialog-header>
            <div class="flex flex-col gap-3 text-sm">
                <p>
                    Type<strong>{{ session.username }}</strong> to confirm deletion of this account.
                </p>
                <p v-if="deleteRooms.length > 0" class="text-amber-300">
                    Owned rooms:{{ deleteRooms.join(', ') }}. Delete or transfer them first.
                </p>
                <p
                    v-if="deleteError !== ''"
                    class="text-sm text-red-400"
                    data-testid="account-delete-error"
                >
                    {{ deleteError }}
                </p>
                <label class="field-stack" for="account-delete-name">
                    Username
                    <ui-input
                        id="account-delete-name"
                        v-model="typedName"
                        class="input-tint"
                        autocomplete="off"
                        data-testid="account-delete-username"
                    />
                </label>
                <label v-if="session.hasPassword" class="field-stack" for="account-delete-password">
                    Current password
                    <ui-input
                        id="account-delete-password"
                        v-model="deletePassword"
                        class="input-tint"
                        type="password"
                        autocomplete="current-password"
                        data-testid="account-delete-password"
                    />
                </label>
                <div class="flex gap-2">
                    <ui-button
                        variant="outline"
                        type="button"
                        :disabled="deleteBusy"
                        data-testid="account-delete-cancel"
                        @click="confirmOpen = false"
                    >
                        Cancel
                    </ui-button>
                    <ui-button
                        variant="secondary"
                        type="button"
                        :disabled="deleteBusy"
                        data-testid="account-delete-confirm"
                        @click="onDelete"
                    >
                        {{ deleteBusy ? 'Deleting…' : 'Delete account' }}
                    </ui-button>
                </div>
            </div>
        </dialog-content>
    </ui-dialog>
</template>

<style scoped>
    @reference "../../style.css";

    .account-display-form {
        @apply mt-3 flex max-w-sm flex-col gap-2;
    }
</style>

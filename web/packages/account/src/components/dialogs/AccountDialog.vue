// Account dialog: read-only username, editable // display name (POST /api/account/display-name),
OIDC link/unlink, add or // change password, delete account (DELETE /api/account), logout. Mounted
// once in App.vue; opened from the header Profile item or /account route.
<script setup lang="ts">
import { ApiError, api } from '@bakawatch/api/index.ts';
import {
    useDeleteAccountMutation,
    useLogoutMutation,
    useSetDisplayNameMutation,
    useUnlinkOidcMutation,
} from '@bakawatch/api/mutations.ts';
import { useSession } from '@bakawatch/core/composables/useSession.ts';
import { guardedAsync } from '@bakawatch/shared/utils/guard.ts';
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import {
    DialogContent,
    DialogDescription,
    DialogHeader,
    DialogTitle,
    UiDialog,
} from '@bakawatch/ui/components/dialog/index.ts';
import { UiInput } from '@bakawatch/ui/components/input/index.ts';
import { computed, ref, watch } from 'vue';
import { useRouter } from 'vue-router';

import { refreshSessionAfterAction } from '../../composables/refreshSessionAfterAction';
import PasswordForm from '../auth/PasswordForm.vue';

const { open: openProp } = defineProps<{ open: boolean }>();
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
    get: () => openProp,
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
    await guardedAsync(
        async () => {
            // /api/me lists 'local' exactly when a password is set, so the OIDC
            // provider is the first other login method (default 'oidc').
            const provider =
                session.value.loginMethods.find((method) => method !== 'local') ?? 'oidc';
            await unlinkOidcMutation.mutateAsync(provider);
            await refreshSessionAfterAction(fetchMe);
        },
        (error_) => {
            error.value = error_ instanceof Error ? error_.message : 'Unlink failed.';
        },
    );
    busy.value = false;
}

async function onLogout(): Promise<void> {
    busy.value = true;
    error.value = '';
    await guardedAsync(
        async () => {
            await logoutMutation.mutateAsync();
            await refreshSessionAfterAction(fetchMe);
            close();
            await router.push('/');
        },
        (error_) => {
            error.value = error_ instanceof Error ? error_.message : 'Logout failed.';
        },
    );
    busy.value = false;
}

async function onSaveDisplayName(): Promise<void> {
    displayBusy.value = true;
    displayError.value = '';
    displayDone.value = '';
    await guardedAsync(
        async () => {
            const saved = await displayNameMutation.mutateAsync(
                displayDraft.value.trim() === '' ? null : displayDraft.value,
            );
            displayDraft.value = saved ?? '';
            displayDone.value = saved === null ? 'Display name cleared.' : 'Display name saved.';
            await refreshSessionAfterAction(fetchMe);
        },
        (error_) => {
            displayError.value = error_ instanceof Error ? error_.message : 'Save failed.';
        },
    );
    displayBusy.value = false;
}

function openConfirm(): void {
    deleteError.value = '';
    deleteRooms.value = [];
    typedName.value = '';
    deletePassword.value = '';
    confirmOpen.value = true;
}

// Reset the confirm fields and check the typed username against the session.
function beginDelete(): boolean {
    deleteBusy.value = true;
    deleteError.value = '';
    deleteRooms.value = [];
    const expected = session.value.username ?? '';
    if (typedName.value.trim().toLowerCase() === expected.toLowerCase()) {
        return true;
    }
    deleteError.value = 'Type your username to confirm.';
    deleteBusy.value = false;
    return false;
}

async function submitDelete(): Promise<void> {
    await deleteAccountMutation.mutateAsync({
        ...(session.value.hasPassword ? { currentPassword: deletePassword.value } : {}),
        typedUsername: typedName.value.trim(),
    });
    confirmOpen.value = false;
    close();
    await refreshSessionAfterAction(fetchMe);
    await router.push('/');
}

function reportDeleteFailure(failure: unknown): void {
    if (failure instanceof ApiError && failure.code === 'owned-rooms') {
        const rooms = (failure as ApiError & { rooms?: string[] }).rooms ?? [];
        deleteRooms.value = rooms;
        deleteError.value =
            rooms.length > 0
                ? `Delete or transfer your rooms first: ${rooms.join(', ')}.`
                : 'Delete or transfer your rooms first.';
        return;
    }
    deleteError.value = failure instanceof Error ? failure.message : 'Delete failed.';
}

async function onDelete(): Promise<void> {
    if (!beginDelete()) {
        return;
    }
    await guardedAsync(
        async () => {
            await submitDelete();
        },
        (error_) => {
            reportDeleteFailure(error_);
        },
    );
    deleteBusy.value = false;
}

// The dialog mounts once in App.vue, so session data is refreshed on
// every open rather than on mount.
watch(
    () => openProp,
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
                                {{ displayBusy ? 'Saving...' : 'Save' }}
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
                        {{ deleteBusy ? 'Deleting...' : 'Delete account' }}
                    </ui-button>
                </div>
            </div>
        </dialog-content>
    </ui-dialog>
</template>

<style scoped>
@reference "@bakawatch/ui/style.css";

.account-display-form {
    @apply mt-3 flex max-w-sm flex-col gap-2;
}
</style>

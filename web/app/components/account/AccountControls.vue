<script setup lang="ts">
    // Account controls shared by the app header and the room header. Logged in:
    // one account dropdown (Profile, My rooms, Settings, Log out). Anonymous:
    // Log in, Register and the device Preferences gear.
    import { SettingsIcon, UserIcon } from '@lucide/vue';
    import { computed, onMounted } from 'vue';
    import { useRouter } from 'vue-router';
    import { Button as UiButton } from '@/components/ui/button';
    import {
        DropdownMenu,
        DropdownMenuContent,
        DropdownMenuItem,
        DropdownMenuSeparator,
        DropdownMenuTrigger,
    } from '@/components/ui/dropdown-menu';
    import { Skeleton } from '@/components/ui/skeleton';
    import { useLogoutMutation } from '../../api/mutations';
    import { useSession } from '../../composables/useSession';
    import { useAccountDialogStore } from '../../stores/account-dialog';
    import { useAuthModalStore } from '../../stores/auth-modal';
    import { useMyRoomsStore } from '../../stores/my-rooms';
    import { useSettingsDialogStore } from '../../stores/settings-dialog';

    const router = useRouter();
    const { session, known, fetchMe, ensureKnown } = useSession();
    const authModal = useAuthModalStore();
    const accountDialog = useAccountDialogStore();
    const myRooms = useMyRoomsStore();
    const settingsDialog = useSettingsDialogStore();
    const logoutMutation = useLogoutMutation();

    const isLoggedIn = computed(() => session.value.status === 'logged-in');
    const accountLabel = computed(() =>
        (session.value.displayName ?? '').trim() !== ''
            ? (session.value.displayName as string)
            : (session.value.username ?? ''),
    );

    async function onLogout(): Promise<void> {
        await logoutMutation.mutateAsync();
        await fetchMe();
        await router.push('/');
    }

    // Pages that never ask for the session still need it: load it once here.
    onMounted(() => {
        void ensureKnown();
    });
</script>

<template>
    <div class="flex items-center gap-1.5">
        <skeleton v-if="!known" class="h-7 w-24 motion-reduce:animate-none" aria-hidden="true" />
        <template v-else-if="isLoggedIn">
            <dropdown-menu>
                <dropdown-menu-trigger as-child>
                    <ui-button variant="outline" size="xs" class="max-w-36 min-w-0">
                        <user-icon class="size-3.5 shrink-0" aria-hidden="true" />
                        <span class="min-w-0 truncate">{{ accountLabel }}</span>
                    </ui-button>
                </dropdown-menu-trigger>
                <dropdown-menu-content align="end">
                    <dropdown-menu-item @select="accountDialog.show()">Profile</dropdown-menu-item>
                    <dropdown-menu-separator />
                    <dropdown-menu-item @select="myRooms.show()">My rooms</dropdown-menu-item>
                    <dropdown-menu-item @select="settingsDialog.show()"
                        >Settings</dropdown-menu-item
                    >
                    <dropdown-menu-separator />
                    <dropdown-menu-item @select="() => void onLogout()">Log out</dropdown-menu-item>
                </dropdown-menu-content>
            </dropdown-menu>
        </template>
        <template v-else>
            <ui-button variant="ghost" size="xs" @click="authModal.openLogin()">Log in</ui-button>
            <ui-button variant="outline" size="xs" @click="authModal.openRegister()"
                >Register</ui-button
            >
            <ui-button
                variant="ghost"
                size="icon-sm"
                aria-label="Preferences"
                title="Preferences"
                @click="settingsDialog.show()"
            >
                <settings-icon class="size-4" aria-hidden="true" />
            </ui-button>
        </template>
    </div>
</template>

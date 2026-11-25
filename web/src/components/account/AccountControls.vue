<script setup lang="ts">
    // Account controls shared by the app header and the room header. Logged in:
    // one account dropdown (Profile, My rooms, Settings, Log out). Anonymous:
    // Log in, Register and the device Preferences gear.
    import { SettingsIcon, UserIcon } from '@lucide/vue';
    import UButton from '@nuxt/ui/components/Button.vue';
    import UDropdownMenu from '@nuxt/ui/components/DropdownMenu.vue';
    import USkeleton from '@nuxt/ui/components/Skeleton.vue';
    import { computed, onMounted } from 'vue';
    import { useRouter } from 'vue-router';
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
    const accountItems = computed(() => [
        [
            {
                label: 'Profile',
                onSelect: () => accountDialog.show(),
            },
        ],
        [
            {
                label: 'My rooms',
                onSelect: () => myRooms.show(),
            },
            {
                label: 'Settings',
                onSelect: () => settingsDialog.show(),
            },
        ],
        [
            {
                label: 'Log out',
                onSelect: () => void onLogout(),
            },
        ],
    ]);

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
        <u-skeleton v-if="!known" class="h-7 w-24 motion-reduce:animate-none" aria-hidden="true" />
        <template v-else-if="isLoggedIn">
            <u-dropdown-menu :items="accountItems" :content="{ align: 'end' }">
                <u-button
                    type="button"
                    color="neutral"
                    variant="outline"
                    size="sm"
                    class="max-w-36 min-w-0"
                >
                    <user-icon class="size-3.5 shrink-0" aria-hidden="true" />
                    <span class="min-w-0 truncate">{{ accountLabel }}</span>
                </u-button>
            </u-dropdown-menu>
        </template>
        <template v-else>
            <u-button
                type="button"
                color="neutral"
                variant="ghost"
                size="sm"
                @click="authModal.openLogin()"
            >
                Log in
            </u-button>
            <u-button
                type="button"
                color="neutral"
                variant="outline"
                size="sm"
                @click="authModal.openRegister()"
            >
                Register
            </u-button>
            <u-button
                type="button"
                color="neutral"
                variant="ghost"
                square
                size="sm"
                aria-label="Preferences"
                title="Preferences"
                @click="settingsDialog.show()"
            >
                <settings-icon class="size-4" aria-hidden="true" />
            </u-button>
        </template>
    </div>
</template>

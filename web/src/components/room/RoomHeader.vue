// Room top bar: brand, room name with Copy room link, playback state and media name on the left;
the sidebar toggle and the account control on the right. Room actions (Embeds, Settings, Delete
room) live in the sidebar. Emits only; the page owns every dialog and the socket.
<script setup lang="ts">
    import {
        CheckIcon,
        CopyIcon,
        PanelRightCloseIcon,
        PanelRightOpenIcon,
        UserIcon,
    } from '@lucide/vue';
    import UButton from '@nuxt/ui/components/Button.vue';
    import UDropdownMenu from '@nuxt/ui/components/DropdownMenu.vue';
    import { type ComponentPublicInstance, computed, nextTick, ref, watch } from 'vue';
    import { useRouter } from 'vue-router';
    import { useLogoutMutation } from '../../api/mutations';
    import { useCopiedFlag } from '../../composables/useCopiedFlag';
    import { useSession } from '../../composables/useSession';
    import { useAccountDialogStore } from '../../stores/account-dialog';
    import { useAuthModalStore } from '../../stores/auth-modal';
    import { useMyRoomsStore } from '../../stores/my-rooms';
    import { useRoomStore } from '../../stores/room';
    import { headerAuthor, roomTitle } from '../../utils/roomTitle';

    const props = defineProps<{
        slug: string;
        panelOpen: boolean;
        paused: boolean | null;
        mediaName: string;
        mediaAuthor: string | null;
    }>();

    const emit = defineEmits<(e: 'toggle-panel') => void>();

    const router = useRouter();
    const { session, fetchMe } = useSession();
    const authModal = useAuthModalStore();
    const accountDialog = useAccountDialogStore();
    const myRooms = useMyRoomsStore();
    const roomStore = useRoomStore();
    // The display name when set, otherwise the slug.
    const title = computed(() => roomTitle(props.slug, roomStore.displayName));
    // Current media author for the header suffix; null hides the suffix.
    const authorName = computed(() => headerAuthor(props.mediaAuthor));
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

    const { copied, set: setCopied } = useCopiedFlag();
    const copyButton = ref<ComponentPublicInstance | null>(null);
    const panelToggle = ref<ComponentPublicInstance | null>(null);

    // The page sends focus back here when the mobile panel closes.
    function focusToggle(): void {
        (panelToggle.value?.$el as HTMLElement | undefined)?.focus();
    }

    defineExpose({ focusToggle });
    const playbackLabel = computed(() => {
        if (props.paused === null) {
            return 'Idle';
        }
        return props.paused ? 'Paused' : 'Playing';
    });

    // Animates the copy button width from its old size to the size the new
    // label needs. Runs on every change of `copied`, including the timed revert.
    watch(copied, async () => {
        const el = copyButton.value?.$el as HTMLElement | undefined;
        const from = el?.offsetWidth ?? 0;
        await nextTick();
        if (el === undefined || from === 0) {
            return;
        }
        el.style.width = 'auto';
        const to = el.offsetWidth;
        if (to === from) {
            el.style.width = '';
            return;
        }
        el.style.transition = 'none';
        el.style.width = `${from}px`;
        void el.offsetWidth;
        el.style.transition = 'width 200ms ease';
        el.style.width = `${to}px`;
        el.addEventListener(
            'transitionend',
            () => {
                el.style.width = '';
                el.style.transition = '';
            },
            { once: true },
        );
    });

    async function copyRoomLink(): Promise<void> {
        try {
            await navigator.clipboard.writeText(`${window.location.origin}/room/${props.slug}`);
            setCopied(true);
        } catch {
            setCopied(false);
        }
    }
</script>

<template>
    <div class="flex flex-wrap items-center gap-2">
        <router-link to="/" class="text-sm font-semibold tracking-tight text-foreground">
            bakawatch
        </router-link>
        <span class="room-header-divider" aria-hidden="true" />
        <h1 class="room-header-title">
            Room {{ title
            }}<span v-if="authorName !== null" class="font-normal text-muted-foreground">
                - {{ authorName }}</span
            >
        </h1>
        <u-button
            ref="copyButton"
            type="button"
            color="neutral"
            variant="outline"
            size="sm"
            @click="copyRoomLink"
        >
            <copy-icon v-if="!copied" class="size-3.5" aria-hidden="true" />
            <check-icon v-else class="size-3.5" aria-hidden="true" />
            {{ copied ? 'Copied' : 'Copy room link' }}
        </u-button>
        <div class="room-header-status">
            <span class="room-header-playback-badge">
                {{ playbackLabel }}
            </span>
            <span class="min-w-0 truncate text-muted-foreground">{{ props.mediaName }}</span>
        </div>
        <div class="flex items-center gap-1.5">
            <u-button
                ref="panelToggle"
                type="button"
                color="neutral"
                variant="outline"
                square
                size="sm"
                :aria-label="props.panelOpen ? 'Hide panel' : 'Show panel'"
                :title="props.panelOpen ? 'Hide panel' : 'Show panel'"
                :aria-pressed="props.panelOpen"
                @click="emit('toggle-panel')"
            >
                <panel-right-close-icon v-if="props.panelOpen" class="size-4" aria-hidden="true" />
                <panel-right-open-icon v-else class="size-4" aria-hidden="true" />
            </u-button>
            <template v-if="isLoggedIn">
                <u-button
                    type="button"
                    color="neutral"
                    variant="ghost"
                    size="sm"
                    @click="myRooms.show()"
                >
                    My rooms
                </u-button>
                <u-dropdown-menu :items="accountItems" :content="{ align: 'end' }">
                    <u-button type="button" color="neutral" variant="outline" size="sm">
                        <user-icon class="size-3.5" aria-hidden="true" />
                        {{ accountLabel }}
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
            </template>
        </div>
    </div>
</template>

<style scoped>
    @reference "../../style.css";

    .room-header-divider {
        @apply hidden h-4 w-px bg-border sm:block;
    }

    .room-header-title {
        @apply min-w-0 truncate text-sm font-semibold text-foreground;
    }

    .room-header-status {
        @apply flex min-w-0 flex-1 items-center gap-2 text-sm;
    }

    .room-header-playback-badge {
        @apply shrink-0 rounded-full border border-border px-2 py-0.5 text-xs text-muted-foreground;
    }
</style>

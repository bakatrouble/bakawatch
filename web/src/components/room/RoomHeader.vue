// Room top bar: brand, room name with Copy room link, playback state and media name on the left;
the sidebar toggle and the account controls on the right. Room actions (Embeds, Settings, Delete
room) live in the sidebar. Emits only; the page owns every dialog and the socket.
<script setup lang="ts">
    import { CheckIcon, CopyIcon, PanelRightCloseIcon, PanelRightOpenIcon } from '@lucide/vue';
    import UButton from '@nuxt/ui/components/Button.vue';
    import { type ComponentPublicInstance, computed, ref } from 'vue';
    import { useCopiedFlag } from '../../composables/useCopiedFlag';
    import { useRoomStore } from '../../stores/room';
    import { originalMediaLink } from '../../utils/mediaLink';
    import { headerAuthor, roomTitle } from '../../utils/roomTitle';
    import AccountControls from '../account/AccountControls.vue';

    const props = defineProps<{
        slug: string;
        panelOpen: boolean;
        paused: boolean | null;
        mediaName: string;
        mediaAuthor: string | null;
        mediaSourceUrl: string;
    }>();

    const emit = defineEmits<(e: 'toggle-panel') => void>();

    const roomStore = useRoomStore();
    // The display name when set, otherwise the slug.
    const title = computed(() => roomTitle(props.slug, roomStore.displayName));
    // Current media author for the header suffix; null hides the suffix.
    const authorName = computed(() => headerAuthor(props.mediaAuthor));
    // The media name links to the original page; null keeps it plain text.
    const mediaLink = computed(() => originalMediaLink(props.mediaSourceUrl));

    const { copied, set: setCopied } = useCopiedFlag();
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
    <div class="room-header">
        <router-link
            to="/"
            class="room-header-brand text-sm font-semibold tracking-tight text-foreground"
        >
            bakawatch
        </router-link>
        <span class="room-header-divider" aria-hidden="true" />
        <div class="room-header-heading">
            <h1 class="room-header-title">Room {{ title }}</h1>
            <u-button
                type="button"
                color="neutral"
                variant="outline"
                square
                size="sm"
                class="room-header-hit shrink-0"
                aria-label="Copy room link"
                :title="copied ? 'Copied' : 'Copy room link'"
                @click="copyRoomLink"
            >
                <copy-icon v-if="!copied" class="size-3.5" aria-hidden="true" />
                <check-icon v-else class="size-3.5" aria-hidden="true" />
            </u-button>
        </div>
        <div class="room-header-status">
            <span class="room-header-playback-badge">
                {{ playbackLabel }}
            </span>
            <span v-if="authorName !== null" class="room-header-author">{{ authorName }}</span>
            <span
                v-if="authorName !== null && props.mediaName !== ''"
                class="shrink-0 text-muted-foreground"
                aria-hidden="true"
                >–</span
            >
            <a
                v-if="mediaLink !== null"
                class="room-header-media-link"
                :href="mediaLink"
                target="_blank"
                rel="noopener noreferrer"
                :title="props.mediaSourceUrl"
                >{{
                    props.mediaName
                }}</a
            >
            <span v-else class="min-w-0 truncate text-muted-foreground">{{ props.mediaName }}</span>
        </div>
        <div class="room-header-controls">
            <u-button
                ref="panelToggle"
                type="button"
                color="neutral"
                variant="outline"
                square
                size="sm"
                class="room-header-hit"
                :aria-label="props.panelOpen ? 'Hide panel' : 'Show panel'"
                :title="props.panelOpen ? 'Hide panel' : 'Show panel'"
                :aria-pressed="props.panelOpen"
                @click="emit('toggle-panel')"
            >
                <panel-right-close-icon v-if="props.panelOpen" class="size-4" aria-hidden="true" />
                <panel-right-open-icon v-else class="size-4" aria-hidden="true" />
            </u-button>
            <account-controls />
        </div>
    </div>
</template>

<style scoped>
    @reference "../../style.css";

    /* Phone (below sm): three rows, each one fixed on purpose. Row 1 is the
       brand and the controls, row 2 the room title with its copy button, row 3
       the media status. From sm up it is one row in DOM order. */
    .room-header {
        @apply flex flex-wrap items-center gap-2;
    }

    .room-header-brand {
        @apply order-1 shrink-0 sm:order-none;
    }

    .room-header-divider {
        @apply hidden h-4 w-px bg-border sm:block;
    }

    .room-header-heading {
        @apply order-3 flex min-w-0 basis-full items-center gap-2 sm:order-none sm:basis-auto sm:max-w-[25%];
    }

    .room-header-title {
        @apply min-w-0 truncate text-sm font-semibold text-foreground;
    }

    .room-header-controls {
        @apply order-2 ml-auto flex shrink-0 items-center gap-1.5 sm:order-none;
    }

    .room-header-status {
        /* Full row on phones, so the badge, the author and a truncated media
           title all fit. From sm it grows from 8rem and keeps 12rem, so a long
           room title truncates before the media name does. */
        @apply order-4 flex min-w-0 grow shrink basis-full items-center gap-2 text-sm sm:order-none sm:basis-32 sm:min-w-48;
    }

    /* Icon-only header buttons keep their size; on touch screens the hit area
       grows to about 44px around them. */
    .room-header-hit {
        @apply relative;
    }

    @media (pointer: coarse) {
        .room-header-hit::before {
            content: "";
            position: absolute;
            top: 50%;
            left: 50%;
            width: 2.75rem;
            height: 2.75rem;
            transform: translate(-50%, -50%);
        }
    }

    .room-header-media-link {
        @apply min-w-0 truncate text-muted-foreground hover:text-foreground hover:underline focus-visible:rounded-sm focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none;
    }

    .room-header-author {
        @apply max-w-[40%] shrink-0 truncate font-semibold text-foreground;
    }

    .room-header-playback-badge {
        @apply shrink-0 rounded-full border border-border px-2 py-0.5 text-xs text-muted-foreground;
    }
</style>

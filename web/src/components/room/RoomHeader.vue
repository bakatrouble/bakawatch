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
    <div class="flex flex-wrap items-center gap-2">
        <router-link to="/" class="text-sm font-semibold tracking-tight text-foreground">
            bakawatch
        </router-link>
        <span class="room-header-divider" aria-hidden="true" />
        <h1 class="room-header-title">Room {{ title }}</h1>
        <u-button
            type="button"
            color="neutral"
            variant="outline"
            square
            size="sm"
            aria-label="Copy room link"
            :title="copied ? 'Copied' : 'Copy room link'"
            @click="copyRoomLink"
        >
            <copy-icon v-if="!copied" class="size-3.5" aria-hidden="true" />
            <check-icon v-else class="size-3.5" aria-hidden="true" />
        </u-button>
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
            <account-controls />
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
        /* Grows from 8rem, so at phone widths the group wraps onto its own line
           with room for the badge and a truncated title instead of being squeezed
           under the badge and overflowing the header. */
        @apply flex min-w-0 grow shrink basis-32 items-center gap-2 text-sm;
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

<!--
  Room top bar: the shared app header, with the room name and Copy room link, playback state
  and media name on the left and the sidebar toggle on the right. Room actions (Embeds, Settings,
  Delete room) live in the sidebar. Emits only; the page owns every dialog and the socket.
-->
<script setup lang="ts">
    import { Check, Copy, PanelRightClose, PanelRightOpen, Pause, Play } from '@lucide/vue';
    import { type ComponentPublicInstance, computed, ref } from 'vue';
    import { Button as UiButton } from '@/components/ui/button';
    import { useCopiedFlag } from '../../composables/useCopiedFlag';
    import { useRoomStore } from '../../stores/room';
    import { originalMediaLink } from '../../utils/mediaLink';
    import { headerAuthor, roomTitle } from '../../utils/roomTitle';
    import AppHeader from '../common/AppHeader.vue';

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
    // Same filled play and pause icons as the viewers list; idle has no icon.
    const playbackIcon = computed(() => {
        if (props.paused === null) {
            return null;
        }
        return props.paused ? Pause : Play;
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
    <app-header class="border-b border-border">
        <template #left>
            <span class="room-header-divider" aria-hidden="true" />
            <div class="room-header-heading">
                <h1 class="room-header-title" data-testid="room-header-title">Room{{ title }}</h1>
                <ui-button
                    type="button"
                    variant="outline"
                    size="icon-sm"
                    class="room-header-hit shrink-0"
                    aria-label="Copy room link"
                    data-testid="room-copy-link"
                    :title="copied ? 'Copied' : 'Copy room link'"
                    @click="copyRoomLink"
                >
                    <copy v-if="!copied" class="size-3.5" aria-hidden="true" />
                    <check v-else class="size-3.5" aria-hidden="true" />
                </ui-button>
            </div>
            <div class="room-header-status">
                <span
                    v-if="playbackIcon !== null"
                    class="room-header-playback-badge"
                    role="img"
                    :aria-label="playbackLabel"
                    :title="playbackLabel"
                >
                    <component
                        :is="playbackIcon"
                        class="size-3.5"
                        fill="currentColor"
                        aria-hidden="true"
                    />
                </span>
                <span
                    v-if="authorName !== null"
                    class="room-header-author"
                    data-testid="room-header-author"
                >
                    {{ authorName }}
                </span>
                <span
                    v-if="authorName !== null && props.mediaName !== ''"
                    class="shrink-0 text-muted-foreground"
                    aria-hidden="true"
                >
                    –
                </span>
                <a
                    v-if="mediaLink !== null"
                    class="room-header-media-link"
                    :href="mediaLink"
                    target="_blank"
                    rel="noopener noreferrer"
                    :title="props.mediaSourceUrl"
                >
                    {{ props.mediaName }}
                </a>
                <span v-else class="min-w-0 truncate text-muted-foreground">
                    {{ props.mediaName }}
                </span>
            </div>
        </template>
        <template #right>
            <ui-button
                ref="panelToggle"
                type="button"
                variant="outline"
                size="icon-sm"
                class="room-header-hit"
                data-testid="room-panel-toggle"
                :aria-label="props.panelOpen ? 'Hide panel' : 'Show panel'"
                :title="props.panelOpen ? 'Hide panel' : 'Show panel'"
                :aria-pressed="props.panelOpen"
                @click="emit('toggle-panel')"
            >
                <panel-right-close v-if="props.panelOpen" class="size-4" aria-hidden="true" />
                <panel-right-open v-else class="size-4" aria-hidden="true" />
            </ui-button>
        </template>
    </app-header>
</template>

<style scoped>
    @reference "../../style.css";

    .room-header-divider {
        @apply hidden h-4 w-px bg-border sm:block;
    }

    .room-header-heading {
        @apply order-3 flex min-w-0 basis-full items-center gap-2 sm:order-none sm:basis-auto sm:max-w-[25%];
    }

    .room-header-title {
        @apply min-w-0 truncate text-sm font-semibold text-foreground;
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
        @apply inline-flex shrink-0 items-center rounded-full border border-border p-1 text-muted-foreground;
    }
</style>

<script setup lang="ts">
    // One playlist item: thumbnail, title, author, link with copy, status, and the
    // owner actions. No surface of its own: the list draws the separators, and the
    // playing row (position 0) gets the accent bar and equalizer.
    import { Check, Copy, Film, LoaderCircle } from '@lucide/vue';
    import { ref } from 'vue';
    import { Button as UiButton } from '@/components/ui/button';
    import { thumbnailForItem } from '../../composables/playlistDrag';
    import { describePlaylistRow } from '../../composables/playlistMessages';
    import type { PlaylistController, PlaylistSnapshotItem } from '../../composables/usePlaylist';
    import { originalMediaLink } from '../../utils/mediaLink';
    import PlaylistRowActions from './PlaylistRowActions.vue';

    const props = defineProps<{
        item: PlaylistSnapshotItem;
        position: number;
        playing: boolean;
        canMutate: boolean;
        count: number;
        controller: PlaylistController;
    }>();

    const copied = ref(false);

    function displayUrl(): string {
        return props.item.sourceUrl !== '' ? props.item.sourceUrl : props.item.playableUrl;
    }

    function shortUrl(): string {
        return displayUrl().replace(/^https?:\/\/(www\.)?/, '');
    }

    async function copyUrl(): Promise<void> {
        if (displayUrl() === '') {
            return;
        }
        try {
            await navigator.clipboard.writeText(displayUrl());
            copied.value = true;
        } catch {
            copied.value = false;
        }
    }

    function label(): string {
        return describePlaylistRow(props.item).label;
    }

    // Server or YouTube frame only once the item is ready:
    // resolving rows keep the placeholder + spinner, never a thumbnail.
    function thumbnail(): string | null {
        if (!describePlaylistRow(props.item).showThumbnail) {
            return null;
        }
        return thumbnailForItem(props.item);
    }

    function positionText(): string {
        return String(props.position).padStart(2, '0');
    }
</script>

<template>
    <li
        class="relative flex items-center gap-3 px-3 py-2.5 transition-colors duration-150 select-none"
        :class="props.playing ? '' : 'hover:bg-muted/60'"
        data-testid="playlist-row"
    >
        <span
            v-if="props.playing"
            class="absolute inset-y-2 left-0 w-1 rounded-r bg-primary"
            aria-hidden="true"
        />
        <div class="flex size-4 shrink-0 items-center justify-center">
            <div
                v-if="props.playing"
                class="flex size-3.5 items-end justify-center gap-0.5"
                aria-hidden="true"
            >
                <span class="h-3 w-0.5 animate-pulse rounded-full bg-primary" />
                <span
                    class="h-4 w-0.5 animate-pulse rounded-full bg-primary"
                    style="animation-delay: 150ms"
                />
                <span
                    class="h-2 w-0.5 animate-pulse rounded-full bg-primary"
                    style="animation-delay: 300ms"
                />
            </div>
            <span v-else class="font-mono text-xs text-muted-foreground tabular-nums">
                {{ positionText() }}
            </span>
        </div>

        <div
            class="relative aspect-video w-20 shrink-0 overflow-hidden rounded-md border border-border bg-zinc-800"
        >
            <img
                v-if="thumbnail()"
                :src="thumbnail() ?? undefined"
                alt=""
                loading="lazy"
                class="size-full object-cover"
            >
            <div v-else class="playlist-thumb-fallback" aria-hidden="true">
                <film class="size-4" />
            </div>
            <div v-if="props.item.isLive" class="playlist-live-badge absolute right-1 bottom-1">
                live
            </div>
        </div>

        <div class="min-w-0 flex-1 space-y-0.5">
            <p
                class="playlist-row-title truncate text-sm font-semibold"
                :class="props.playing ? 'text-primary' : 'text-foreground'"
                :title="label()"
            >
                {{ label() }}
            </p>
            <p
                v-if="props.item.author"
                class="playlist-row-author truncate text-xs text-muted-foreground"
            >
                {{ props.item.author }}
            </p>
            <div v-if="displayUrl() !== ''" class="flex min-w-0 items-center gap-1.5">
                <a
                    v-if="originalMediaLink(props.item.sourceUrl) !== null"
                    class="playlist-row-url-text playlist-row-url-link truncate text-[11px] text-muted-foreground hover:text-foreground"
                    data-testid="playlist-row-link"
                    :href="originalMediaLink(props.item.sourceUrl) ?? undefined"
                    target="_blank"
                    rel="noopener noreferrer"
                    :title="displayUrl()"
                >
                    {{ shortUrl() }}
                </a>
                <span
                    v-else
                    class="playlist-row-url-text truncate text-[11px] text-muted-foreground"
                    :title="displayUrl()"
                >
                    {{ shortUrl() }}
                </span>
                <ui-button
                    size="xs"
                    data-testid="playlist-row-copy"
                    variant="ghost"
                    aria-label="Copy media URL"
                    :title="copied ? 'Copied' : 'Copy media URL'"
                    @click="copyUrl"
                >
                    <check v-if="copied" class="size-3.5" aria-hidden="true" />
                    <copy v-else class="size-3.5" aria-hidden="true" />
                </ui-button>
                <playlist-row-actions
                    v-if="props.canMutate"
                    :item="props.item"
                    :index="props.position"
                    :count="props.count"
                    :controller="props.controller"
                />
            </div>
            <p
                v-if="describePlaylistRow(props.item).statusKind === 'error'"
                class="text-xs wrap-break-word text-destructive"
            >
                {{ describePlaylistRow(props.item).statusText }}
            </p>
            <p
                v-else-if="describePlaylistRow(props.item).statusKind !== 'ready'"
                class="playlist-row-status flex items-center gap-1 text-xs text-muted-foreground"
            >
                <loader-circle
                    v-if="describePlaylistRow(props.item).statusKind === 'resolving'"
                    class="size-3.5 animate-spin"
                    aria-hidden="true"
                />
                {{ describePlaylistRow(props.item).statusText }}
            </p>
        </div>
    </li>
</template>

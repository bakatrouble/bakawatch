<!-- The owner/co-host action group of one playlist row, drawn inline in the row's
URL line beside the media link. The current row (index 0) gets skip plus the
advance dropdown; other rows get remove. An errored row gets retry and remove. -->
<script setup lang="ts">
    import { Ellipsis, RotateCcw, SkipForward, Trash2 } from '@lucide/vue';
    import { Button as UiButton } from '@/components/ui/button';
    import {
        DropdownMenu,
        DropdownMenuContent,
        DropdownMenuItem,
        DropdownMenuTrigger,
    } from '@/components/ui/dropdown-menu';
    import type { PlaylistController, PlaylistSnapshotItem } from '../../composables/usePlaylist';

    const props = defineProps<{
        item: PlaylistSnapshotItem;
        index: number;
        count: number;
        controller: PlaylistController;
    }>();

    function reAddMenuItems() {
        return [
            {
                label: 'Re-add and advance',
                // Same gate as skip: nothing to advance into past the last item.
                disabled: props.item.sourceUrl === '' || props.index >= props.count - 1,
                onSelect: () => void reAddAndAdvance(),
            },
        ];
    }

    // Re-adds the current item's source to the end of the queue, then advances
    // past it, so it plays again later. The advance waits for the add: a refused
    // add leaves the current item playing.
    async function reAddAndAdvance(): Promise<void> {
        if (props.item.sourceUrl === '') {
            return;
        }
        if (await props.controller.addUrl(props.item.sourceUrl)) {
            props.controller.advanceItem(props.item.id, 'skip');
        }
    }
</script>

<template>
    <div class="ml-auto flex shrink-0 items-center gap-0.5">
        <template v-if="props.item.ingestStatus === 'error'">
            <ui-button
                class="size-6 text-muted-foreground hover:text-foreground"
                type="button"
                variant="ghost"
                size="icon-xs"
                aria-label="retry"
                title="Retry"
                data-testid="playlist-row-retry"
                @click="void props.controller.retryItem(props.item.id)"
            >
                <rotate-ccw class="size-3.5" aria-hidden="true" />
            </ui-button>
            <ui-button
                class="size-6 text-muted-foreground hover:text-destructive"
                type="button"
                variant="ghost"
                size="icon-xs"
                aria-label="remove"
                title="Remove"
                data-testid="playlist-row-remove"
                @click="void props.controller.removeItem(props.item.id)"
            >
                <trash2 class="size-3.5" aria-hidden="true" />
            </ui-button>
        </template>
        <div v-if="props.index === 0" class="flex items-center">
            <ui-button
                class="size-6 rounded-r-none"
                type="button"
                variant="secondary"
                size="icon-xs"
                aria-label="skip"
                title="Skip to next"
                data-testid="playlist-row-skip"
                :disabled="props.index >= props.count - 1"
                @click="props.controller.advanceItem(props.item.id, 'skip')"
            >
                <skip-forward class="size-3.5" aria-hidden="true" />
            </ui-button>
            <dropdown-menu>
                <dropdown-menu-trigger as-child>
                    <ui-button
                        class="-ml-px size-6 rounded-l-none"
                        type="button"
                        variant="secondary"
                        size="icon-xs"
                        aria-label="More advance options"
                        title="More advance options"
                        data-testid="playlist-row-advance-menu"
                    >
                        <ellipsis class="size-3.5" aria-hidden="true" />
                    </ui-button>
                </dropdown-menu-trigger>
                <dropdown-menu-content align="end">
                    <dropdown-menu-item
                        v-for="menuItem in reAddMenuItems()"
                        :key="menuItem.label"
                        data-testid="playlist-row-readd"
                        :disabled="menuItem.disabled"
                        @select="menuItem.onSelect()"
                    >
                        {{ menuItem.label }}
                    </dropdown-menu-item>
                </dropdown-menu-content>
            </dropdown-menu>
        </div>
        <ui-button
            v-else-if="props.item.ingestStatus !== 'error'"
            class="size-6 text-muted-foreground hover:text-destructive"
            type="button"
            variant="ghost"
            size="icon-xs"
            aria-label="remove"
            title="Remove"
            data-testid="playlist-row-remove"
            @click="void props.controller.removeItem(props.item.id)"
        >
            <trash2 class="size-3.5" aria-hidden="true" />
        </ui-button>
    </div>
</template>

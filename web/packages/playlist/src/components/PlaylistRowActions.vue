<!-- The owner/co-host action group of one playlist row, drawn inline in the row's
URL line beside the media link. The current row (index 0) gets skip plus the
advance dropdown; other rows get remove. An errored row gets retry and remove;
a ready row gets refetch, which re-runs the resolver on its source. -->
<script setup lang="ts">
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import {
    DropdownMenu,
    DropdownMenuContent,
    DropdownMenuItem,
    DropdownMenuTrigger,
} from '@bakawatch/ui/components/dropdown-menu/index.ts';
import { Ellipsis, RefreshCw, RotateCcw, SkipForward, Trash2 } from '@lucide/vue';
import { computed } from 'vue';

import type { PlaylistController, PlaylistSnapshotItem } from '../composables/usePlaylist';

const {
    controller,
    count,
    index: indexProp,
    item: itemProp,
} = defineProps<{
    item: PlaylistSnapshotItem;
    index: number;
    count: number;
    controller: PlaylistController;
}>();

// Re-resolving needs a source URL: local-file rows have none.
const canRefetch = computed(() => itemProp.ingestStatus === 'ready' && itemProp.sourceUrl !== '');

function reAddMenuItems() {
    return [
        {
            // Same gate as skip: nothing to advance into past the last item.
            disabled: itemProp.sourceUrl === '' || indexProp >= count - 1,
            label: 'Re-add and advance',
            onSelect: () => void reAddAndAdvance(),
        },
    ];
}

// Re-adds the current item's source to the end of the queue, then advances
// past it, so it plays again later. The advance waits for the add: a refused
// add leaves the current item playing.
async function reAddAndAdvance(): Promise<void> {
    if (itemProp.sourceUrl === '') {
        return;
    }
    if (await controller.addUrl(itemProp.sourceUrl)) {
        controller.advanceItem(itemProp.id, 'skip');
    }
}
</script>

<template>
    <div class="ml-auto flex shrink-0 items-center gap-0.5">
        <template v-if="itemProp.ingestStatus === 'error'">
            <ui-button
                class="size-6 text-muted-foreground hover:text-foreground"
                type="button"
                variant="ghost"
                size="icon-xs"
                aria-label="retry"
                title="Retry"
                data-testid="playlist-row-retry"
                @click="void controller.retryItem(itemProp.id)"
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
                @click="void controller.removeItem(itemProp.id)"
            >
                <trash2 class="size-3.5" aria-hidden="true" />
            </ui-button>
        </template>
        <template v-else>
            <ui-button
                v-if="canRefetch"
                class="size-6 text-muted-foreground hover:text-foreground"
                type="button"
                variant="ghost"
                size="icon-xs"
                aria-label="refetch"
                title="Refetch media"
                data-testid="playlist-row-refetch"
                @click="void controller.retryItem(itemProp.id)"
            >
                <refresh-cw class="size-3.5" aria-hidden="true" />
            </ui-button>
            <ui-button
                v-if="indexProp !== 0"
                class="size-6 text-muted-foreground hover:text-destructive"
                type="button"
                variant="ghost"
                size="icon-xs"
                aria-label="remove"
                title="Remove"
                data-testid="playlist-row-remove"
                @click="void controller.removeItem(itemProp.id)"
            >
                <trash2 class="size-3.5" aria-hidden="true" />
            </ui-button>
        </template>
        <div v-if="indexProp === 0" class="flex items-center">
            <ui-button
                class="size-6 rounded-r-none"
                type="button"
                variant="secondary"
                size="icon-xs"
                aria-label="skip"
                title="Skip to next"
                data-testid="playlist-row-skip"
                :disabled="indexProp >= count - 1"
                @click="controller.advanceItem(itemProp.id, 'skip')"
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
    </div>
</template>

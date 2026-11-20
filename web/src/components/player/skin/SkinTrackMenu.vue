// Searchable audio/caption track list (SYNC-154/156) as pure Vue radio // items. Lists the player
store's tracks in server order, filters by label // and language code, keeps arrow-key navigation
and shows empty states.
<script setup lang="ts">
    import { selectAudioTrack, selectTextTrack, type VideoPlayerStore } from '@videojs/html';
    import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
    import { filterTracks } from '../../../player/track-filter';
    import SkinIcon from './SkinIcon';
    import { findPlayerStore } from './usePlayerSkin';

    interface MenuEntry {
        id: string;
        label: string;
        language: string | null;
        badge: string | null;
    }

    const props = defineProps<{
        kind: 'audio' | 'captions';
    }>();

    const OFF_ID = 'off';
    const rootRef = ref<HTMLDivElement | null>(null);
    let store: VideoPlayerStore | null = null;
    const query = ref('');
    const entries = ref<MenuEntry[]>([]);
    const selectedId = ref('');
    let unsubscribe: (() => void) | null = null;

    const filtered = computed(() => filterTracks(entries.value, query.value));
    const showEmpty = computed(() => query.value.trim() !== '' && filtered.value.length === 0);

    function readEntries(): { list: MenuEntry[]; selected: string } {
        if (!store) {
            return { list: [], selected: '' };
        }
        try {
            if (props.kind === 'audio') {
                const audio = selectAudioTrack(store.state);
                const list = (audio?.audioTrackList ?? []).map((track) => ({
                    id: track.id,
                    label: track.label !== '' ? track.label : (track.language ?? 'Audio'),
                    language: track.language ?? null,
                    badge: null,
                }));
                const selected = (audio?.audioTrackList ?? []).find((track) => track.enabled);
                return { list, selected: selected?.id ?? '' };
            }
            const text = selectTextTrack(store.state);
            const tracks = (text?.textTrackList ?? []).filter(
                (track) => track.kind === 'captions' || track.kind === 'subtitles',
            );
            const counts = new Map<string, number>();
            for (const track of tracks) {
                counts.set(track.label, (counts.get(track.label) ?? 0) + 1);
            }
            const list: MenuEntry[] = [
                { id: OFF_ID, label: 'Off', language: null, badge: null },
                ...tracks.map((track) => ({
                    id: track.id,
                    label: track.label,
                    language: track.language ?? null,
                    badge:
                        (counts.get(track.label) ?? 0) > 1
                            ? track.kind === 'captions'
                                ? 'CC'
                                : 'SUB'
                            : null,
                })),
            ];
            const showing = tracks.find((track) => track.mode === 'showing');
            return { list, selected: showing?.id ?? OFF_ID };
        } catch {
            return { list: [], selected: '' };
        }
    }

    function refresh(): void {
        const next = readEntries();
        entries.value = next.list;
        selectedId.value = next.selected;
    }

    function select(entry: MenuEntry): void {
        if (!store) {
            return;
        }
        try {
            if (props.kind === 'audio') {
                selectAudioTrack(store.state)?.selectAudioTrack(entry.id);
            } else {
                selectTextTrack(store.state)?.selectSubtitlesTrack(
                    entry.id === OFF_ID ? null : entry.id,
                );
            }
        } catch {
            // Engine mid-rebuild; the next store update retries.
        }
        void refresh();
    }

    function itemElements(): HTMLElement[] {
        return [...(rootRef.value?.querySelectorAll<HTMLElement>('[data-menu-item]') ?? [])];
    }

    function onSearchKeydown(event: KeyboardEvent): void {
        if (event.key === 'ArrowDown') {
            event.preventDefault();
            event.stopPropagation();
            itemElements()[0]?.focus();
        } else if (event.key === 'Escape' && query.value !== '') {
            event.stopPropagation();
            query.value = '';
        }
    }

    function onListKeyDown(event: KeyboardEvent): void {
        if (
            event.key !== 'ArrowDown' &&
            event.key !== 'ArrowUp' &&
            event.key !== 'Home' &&
            event.key !== 'End'
        ) {
            return;
        }
        const target = event.target as HTMLElement | null;
        if (!target?.hasAttribute('data-menu-item')) {
            return;
        }
        event.preventDefault();
        event.stopPropagation();
        const items = itemElements();
        const at = items.indexOf(target);
        if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
            const next =
                event.key === 'ArrowDown'
                    ? items[(at + 1 + items.length) % items.length]
                    : items[(at - 1 + items.length) % items.length];
            next?.focus();
        } else {
            const edge = event.key === 'Home' ? items[0] : items[items.length - 1];
            edge?.focus();
        }
    }

    onMounted(() => {
        store = findPlayerStore(rootRef.value);
        if (store) {
            try {
                unsubscribe = store.subscribe(refresh);
            } catch {
                unsubscribe = null;
            }
        }
        refresh();
    });

    onBeforeUnmount(() => {
        try {
            unsubscribe?.();
        } catch {
            // Already torn down.
        }
        unsubscribe = null;
    });
</script>

<template>
    <div ref="rootRef" class="skin-track-menu contents">
        <input
            v-model="query"
            type="search"
            class="mx-2 mb-1 rounded-md bg-white/10 px-2 py-1.5 text-sm outline-none placeholder:text-white/50 focus:bg-white/15"
            placeholder="Search tracks"
            aria-label="Search tracks"
            @keydown="onSearchKeydown"
        >
        <div role="menu" aria-label="Tracks" class="contents" @keydown="onListKeyDown">
            <button
                v-for="entry in filtered"
                :key="entry.id"
                type="button"
                data-menu-item
                role="menuitemradio"
                :aria-checked="selectedId === entry.id"
                class="flex cursor-pointer items-center justify-between gap-1.5 rounded-[8px] px-2 py-1.5 leading-5 text-start whitespace-nowrap tabular-nums outline-2 outline-transparent -outline-offset-2 transition-[background-color,color] duration-150 hover:bg-[#ffffff1a] focus:bg-[#ffffff1a] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white"
                @click="select(entry)"
            >
                <span class="flex min-w-0 items-baseline gap-1">
                    <span class="overflow-hidden text-ellipsis">{{ entry.label }}</span>
                    <sup v-if="entry.badge" class="text-[10px] opacity-65">{{ entry.badge }}</sup>
                </span>
                <skin-icon
                    name="check"
                    class="block h-[18px] w-[18px] shrink-0 drop-shadow-[0_1px_0_rgb(0_0_0/0.15)]"
                    :class="selectedId === entry.id ? 'opacity-100' : 'opacity-0'"
                />
            </button>
        </div>
        <div v-if="showEmpty" class="px-4 py-2 text-sm text-white/65">
            No tracks match this search.
        </div>
        <div v-else-if="entries.length === 0" class="px-4 py-2 text-sm text-white/65">
            No tracks available.
        </div>
    </div>
</template>

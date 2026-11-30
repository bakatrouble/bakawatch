<!-- Searchable audio/caption track list as pure Vue radio items. Lists the player store's tracks
in server order, filters by label and language code, keeps arrow-key navigation and shows empty
states. Automatic tracks (caption kind 'captions', auto-dubbed audio labels) hide behind an
"Auto-generated" nested row; search resets on view switches so each view filters its own list. -->
<script setup lang="ts">
    import { Check, ChevronLeft, ChevronRight } from '@lucide/vue';
    import { selectAudioTrack, selectTextTrack, type VideoPlayerStore } from '@videojs/html';
    import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
    import { Button as UiButton } from '@/components/ui/button';
    import { Input as UiInput } from '@/components/ui/input';
    import { chooseSwitchableAudio, useSwitchableAudio } from '../../../player/audio-choices';
    import { splitMenuEntries, useAutoDubbedAudioLabels } from '../../../player/auto-tracks';
    import { requestCaptionPick, useUnavailableCaptions } from '../../../player/caption-choices';
    import { filterTracks } from '../../../player/track-filter';
    import { findPlayerStore } from './usePlayerSkin';

    interface MenuEntry {
        id: string;
        label: string;
        language: string | null;
        badge: string | null;
        kind: string | null;
        // Listed but not selectable (image subtitles the player cannot show).
        disabled: boolean;
        note: string | null;
    }

    const UNAVAILABLE_NOTE = 'image subtitles not supported';

    const props = defineProps<{
        kind: 'audio' | 'captions';
    }>();

    const OFF_ID = 'off';
    const rootRef = ref<HTMLDivElement | null>(null);
    let store: VideoPlayerStore | null = null;
    const query = ref('');
    const showAuto = ref(false);
    const autoLabels = useAutoDubbedAudioLabels();
    const switchable = useSwitchableAudio();
    const unavailable = useUnavailableCaptions();
    const entries = ref<MenuEntry[]>([]);
    const selectedId = ref('');
    let unsubscribe: (() => void) | null = null;

    const split = computed(() => splitMenuEntries(entries.value, props.kind, autoLabels.value));
    const mainFiltered = computed(() => filterTracks(split.value.manual, query.value));
    const autoFiltered = computed(() => filterTracks(split.value.auto, query.value));
    const hasAuto = computed(() => split.value.auto.length > 0);
    const showEmpty = computed(() => {
        if (query.value.trim() === '') {
            return false;
        }
        return showAuto.value ? autoFiltered.value.length === 0 : mainFiltered.value.length === 0;
    });

    function readEntries(): { list: MenuEntry[]; selected: string } {
        if (!store) {
            return { list: [], selected: '' };
        }
        try {
            // Switchable renditions (own source per track) replace the native
            // audio list, which a single master leaves empty or unselectable.
            if (props.kind === 'audio' && switchable.published.value.length > 0) {
                return {
                    list: switchable.published.value.map((choice) => ({
                        id: choice.id,
                        label: choice.label,
                        language: choice.language,
                        badge: null,
                        kind: null,
                        disabled: false,
                        note: null,
                    })),
                    selected: switchable.selectedId.value ?? '',
                };
            }
            if (props.kind === 'audio') {
                const audio = selectAudioTrack(store.state);
                const list = (audio?.audioTrackList ?? []).map((track) => ({
                    id: track.id,
                    label: track.label !== '' ? track.label : (track.language ?? 'Audio'),
                    language: track.language ?? null,
                    badge: null,
                    kind: null,
                    disabled: false,
                    note: null,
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
                {
                    id: OFF_ID,
                    label: 'Off',
                    language: null,
                    badge: null,
                    kind: null,
                    disabled: false,
                    note: null,
                },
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
                    kind: track.kind,
                    disabled: false,
                    note: null,
                })),
                ...unavailable.published.value.map((label, position) => ({
                    id: `unavailable-${position}`,
                    label,
                    language: null,
                    badge: null,
                    kind: null,
                    disabled: true,
                    note: UNAVAILABLE_NOTE,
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
        if (showAuto.value && split.value.auto.length === 0) {
            showAuto.value = false;
        }
    }

    function openAuto(): void {
        query.value = '';
        showAuto.value = true;
    }

    function goBack(): void {
        query.value = '';
        showAuto.value = false;
    }

    function select(entry: MenuEntry): void {
        if (!store || entry.disabled) {
            return;
        }
        try {
            if (props.kind === 'audio' && switchable.published.value.length > 0) {
                chooseSwitchableAudio(entry.id);
            } else if (props.kind === 'audio') {
                selectAudioTrack(store.state)?.selectAudioTrack(entry.id);
            } else {
                selectTextTrack(store.state)?.selectSubtitlesTrack(
                    entry.id === OFF_ID ? null : entry.id,
                );
                requestCaptionPick(
                    entry.id === OFF_ID ? { kind: 'off' } : { kind: 'track', label: entry.label },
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

    // A new item or a stored audio choice changes the switchable list without
    // a store update, so the menu re-reads on those too.
    watch([switchable.published, switchable.selectedId, unavailable.published], () => refresh());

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
    <div ref="rootRef" class="skin-menu-column">
        <div class="skin-menu-head px-1 pb-1">
            <ui-input
                v-model="query"
                type="search"
                placeholder="Search tracks"
                aria-label="Search tracks"
                @keydown="onSearchKeydown"
            />
        </div>
        <div class="skin-menu-scroll">
            <div
                role="menu"
                aria-label="Tracks"
                data-testid="skin-track-menu"
                class="flex flex-col gap-0.5"
                @keydown="onListKeyDown"
            >
                <template v-if="!showAuto">
                    <ui-button
                        v-for="entry in mainFiltered"
                        :key="entry.id"
                        variant="ghost"
                        size="sm"
                        data-menu-item
                        role="menuitemradio"
                        :aria-checked="selectedId === entry.id"
                        :disabled="entry.disabled"
                        :aria-disabled="entry.disabled"
                        :data-testid="`skin-track-option-${entry.label}`"
                        class="w-full justify-between font-normal focus:bg-accent focus:text-accent-foreground"
                        @click="select(entry)"
                    >
                        <span class="flex min-w-0 items-baseline gap-1">
                            <span class="overflow-hidden text-ellipsis">{{ entry.label }}</span>
                            <sup v-if="entry.badge" class="text-[10px] opacity-65">
                                {{ entry.badge }}
                            </sup>
                        </span>
                        <span v-if="entry.note" class="text-xs text-muted-foreground">
                            {{ entry.note }}
                        </span>
                        <check
                            class="size-4"
                            :class="selectedId === entry.id ? 'opacity-100' : 'opacity-0'"
                        />
                    </ui-button>
                    <ui-button
                        v-if="hasAuto"
                        variant="ghost"
                        size="sm"
                        data-menu-item
                        role="menuitem"
                        class="w-full justify-between font-normal focus:bg-accent focus:text-accent-foreground"
                        @click="openAuto"
                    >
                        <span class="flex-1 text-start">Auto-generated</span>
                        <chevron-right class="size-3.5" />
                    </ui-button>
                </template>
                <template v-else>
                    <ui-button
                        variant="ghost"
                        size="sm"
                        data-menu-item
                        role="menuitem"
                        class="w-full justify-start font-normal focus:bg-accent focus:text-accent-foreground"
                        @click="goBack"
                    >
                        <chevron-left class="size-3.5" />
                        <span class="flex-1 text-start">Back</span>
                    </ui-button>
                    <ui-button
                        v-for="entry in autoFiltered"
                        :key="entry.id"
                        variant="ghost"
                        size="sm"
                        data-menu-item
                        role="menuitemradio"
                        :aria-checked="selectedId === entry.id"
                        class="w-full justify-between font-normal focus:bg-accent focus:text-accent-foreground"
                        @click="select(entry)"
                    >
                        <span class="flex min-w-0 items-baseline gap-1">
                            <span class="overflow-hidden text-ellipsis">{{ entry.label }}</span>
                            <sup v-if="entry.badge" class="text-[10px] opacity-65">
                                {{ entry.badge }}
                            </sup>
                        </span>
                        <check
                            class="size-4"
                            :class="selectedId === entry.id ? 'opacity-100' : 'opacity-0'"
                        />
                    </ui-button>
                </template>
            </div>
            <div v-if="showEmpty" class="px-2 py-1.5 text-sm text-muted-foreground">
                No tracks match this search.
            </div>
            <div v-else-if="entries.length === 0" class="px-2 py-1.5 text-sm text-muted-foreground">
                No tracks available.
            </div>
        </div>
    </div>
</template>

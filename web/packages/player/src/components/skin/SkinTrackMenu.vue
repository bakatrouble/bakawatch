<!-- Searchable audio/caption track list as pure Vue radio items. Lists the player store's tracks
in server order, filters by label and language code, keeps arrow-key navigation and shows empty
states. Automatic tracks (caption kind 'captions', auto-dubbed audio labels) hide behind an
"Auto-generated" nested row; search resets on view switches so each view filters its own list. -->
<script setup lang="ts">
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import { UiInput } from '@bakawatch/ui/components/input/index.ts';
import { Check, ChevronLeft, ChevronRight } from '@lucide/vue';
import { type VideoPlayerStore, selectAudioTrack, selectTextTrack } from '@videojs/html';
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';

import { chooseSwitchableAudio, useSwitchableAudio } from '../../audio-choices';
import { splitMenuEntries, useAutoDubbedAudioLabels } from '../../auto-tracks';
import { requestCaptionPick, useUnavailableCaptions } from '../../caption-choices';
import type { CaptionMenuState } from '../../caption-format';
import { formatToneClass, formatsByLabel, useCaptionMenu } from '../../caption-format';
import {
    assCaptionForSelection,
    engineLabelOf,
    isAssFormat,
    trackForEngineLabel,
} from '../../caption-selection';
import type { CaptionChoice } from '../../media-choices';
import {
    secondaryCaptionLabel,
    secondaryMenuView,
    setSecondaryCaptionLabel,
} from '../../second-caption';
import { filterTracks } from '../../track-filter';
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
    // A styled (ASS/SSA) track: drawn by the overlay, picked through the room.
    styled?: boolean;
}

const UNAVAILABLE_NOTE = 'image subtitles not supported';
const NAV_KEYS = new Set(['ArrowDown', 'ArrowUp', 'Home', 'End']);

// `secondary`: the captions list picks the second subtitle track (drawn on top) instead of the
// primary one; it never reaches the engine or the room.
const { kind: kindProp, secondary = false } = defineProps<{
    kind: 'audio' | 'captions';
    secondary?: boolean;
}>();

const OFF_ID = 'off';
const rootRef = ref<HTMLDivElement | null>(null);
let store: VideoPlayerStore | null = null;
const query = ref('');
const showAuto = ref(false);
const autoLabels = useAutoDubbedAudioLabels();
const switchable = useSwitchableAudio();
const unavailable = useUnavailableCaptions();
const captionMenu = useCaptionMenu();
const formats = computed(() => formatsByLabel(captionMenu.value.tracks));
// The source format of a caption row (none for Off, unavailable or audio rows).
function formatOf(entry: MenuEntry): string | null {
    return entry.kind === null ? null : (formats.value.get(entry.label) ?? null);
}
const entries = ref<MenuEntry[]>([]);
const selectedId = ref('');
let unsubscribe: (() => void) | null = null;

const split = computed(() => splitMenuEntries(entries.value, kindProp, autoLabels.value));
const mainFiltered = computed(() => filterTracks(split.value.manual, query.value));
const autoFiltered = computed(() => filterTracks(split.value.auto, query.value));
const hasAuto = computed(() => split.value.auto.length > 0);
const showEmpty = computed(() => {
    if (query.value.trim() === '') {
        return false;
    }
    return showAuto.value ? autoFiltered.value.length === 0 : mainFiltered.value.length === 0;
});

// Switchable renditions (own source per track) replace the native audio list,
// which a single master leaves empty or unselectable.
function readSwitchableEntries(): { list: MenuEntry[]; selected: string } | null {
    if (kindProp !== 'audio' || switchable.published.value.length === 0) {
        return null;
    }
    return {
        list: switchable.published.value.map((choice) => ({
            badge: null,
            disabled: false,
            id: choice.id,
            kind: null,
            label: choice.label,
            language: choice.language,
            note: null,
        })),
        selected: switchable.selectedId.value ?? '',
    };
}

function readAudioEntries(playerStore: VideoPlayerStore): { list: MenuEntry[]; selected: string } {
    const audio = selectAudioTrack(playerStore.state);
    const list = (audio?.audioTrackList ?? []).map((track) => ({
        badge: null,
        disabled: false,
        id: track.id,
        kind: null,
        label: track.label !== '' ? track.label : (track.language ?? 'Audio'),
        language: track.language ?? null,
        note: null,
    }));
    const selected = (audio?.audioTrackList ?? []).find((track) => track.enabled);
    return { list, selected: selected?.id ?? '' };
}

function captionBadge(
    counts: Map<string, number>,
    label: string,
    kind: string | null,
): string | null {
    if ((counts.get(label) ?? 0) <= 1) {
        return null;
    }
    return kind === 'captions' ? 'CC' : 'SUB';
}

// The name the server gave a row's engine label (the label itself when unlisted).
function serverNameOf(engineLabel: string, captions: readonly CaptionChoice[]): string {
    return trackForEngineLabel(engineLabel, captions)?.label ?? engineLabel;
}

function readTextEntries(
    playerStore: VideoPlayerStore,
    menu: CaptionMenuState,
): { list: MenuEntry[]; selected: string } {
    const text = selectTextTrack(playerStore.state);
    const tracks = (text?.textTrackList ?? []).filter(
        (track) => track.kind === 'captions' || track.kind === 'subtitles',
    );
    // Styled tracks have no engine track; the room's list supplies their rows.
    const styled = menu.tracks.filter((track) => isAssFormat(track.format));
    // Rows carry unique engine labels, so the CC/SUB badge counts the names the
    // server gave: it still tags tracks the server named alike.
    const counts = new Map<string, number>();
    const rowLabels = [
        ...tracks.map((track) => track.label),
        ...styled.map((track) => engineLabelOf(track, menu.tracks)),
    ];
    for (const label of rowLabels) {
        const name = serverNameOf(label, menu.tracks);
        counts.set(name, (counts.get(name) ?? 0) + 1);
    }
    const list: MenuEntry[] = [
        {
            badge: null,
            disabled: false,
            id: OFF_ID,
            kind: null,
            label: 'Off',
            language: null,
            note: null,
        },
        ...tracks.map((track) => ({
            badge: captionBadge(counts, serverNameOf(track.label, menu.tracks), track.kind),
            disabled: false,
            id: track.id,
            kind: track.kind,
            label: track.label,
            language: track.language ?? null,
            note: null,
        })),
        ...styled.map((track) => ({
            badge: captionBadge(counts, track.label, track.kind),
            disabled: false,
            id: track.id,
            kind: track.kind,
            label: engineLabelOf(track, menu.tracks),
            language: track.language ?? null,
            note: null,
            styled: true,
        })),
        ...unavailable.published.value.map((label, position) => ({
            badge: null,
            disabled: true,
            id: `unavailable-${position}`,
            kind: null,
            label,
            language: null,
            note: UNAVAILABLE_NOTE,
        })),
    ];
    const showing = tracks.find((track) => track.mode === 'showing');
    const styledShown = assCaptionForSelection(menu.selection, menu.tracks);
    if (secondary) {
        const primary = styledShown ? engineLabelOf(styledShown, menu.tracks) : showing?.label;
        return secondaryMenuView(list, OFF_ID, primary ?? null);
    }
    return { list, selected: styledShown?.id ?? showing?.id ?? OFF_ID };
}

function readEntries(): { list: MenuEntry[]; selected: string } {
    if (!store) {
        return { list: [], selected: '' };
    }
    try {
        const switchableList = readSwitchableEntries();
        if (switchableList) {
            return switchableList;
        }
        return kindProp === 'audio'
            ? readAudioEntries(store)
            : readTextEntries(store, captionMenu.value);
    } catch (error) {
        console.error('[skin-track-menu] reading the track list failed', error);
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
        if (secondary) {
            setSecondaryCaptionLabel(entry.id === OFF_ID ? null : entry.label);
        } else if (kindProp === 'audio' && switchable.published.value.length > 0) {
            chooseSwitchableAudio(entry.id);
        } else if (kindProp === 'audio') {
            selectAudioTrack(store.state)?.selectAudioTrack(entry.id);
        } else if (entry.styled === true) {
            // The engine has no track for it: clear the engine's choice and let the room pick by label.
            selectTextTrack(store.state)?.selectSubtitlesTrack(null);
            requestCaptionPick({ kind: 'track', label: entry.label });
        } else {
            selectTextTrack(store.state)?.selectSubtitlesTrack(
                entry.id === OFF_ID ? null : entry.id,
            );
            requestCaptionPick(
                entry.id === OFF_ID ? { kind: 'off' } : { kind: 'track', label: entry.label },
            );
        }
    } catch (error) {
        console.error('[skin-track-menu] applying the track pick failed', error);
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

function navTarget(event: KeyboardEvent): HTMLElement | null {
    if (!NAV_KEYS.has(event.key)) {
        return null;
    }
    const target = event.target as HTMLElement | null;
    return target?.hasAttribute('data-menu-item') ? target : null;
}

function stepWithinList(items: HTMLElement[], key: string, at: number): void {
    const step = key === 'ArrowDown' ? 1 : -1;
    items[(at + step + items.length) % items.length]?.focus();
}

function focusEdge(items: HTMLElement[], key: string): void {
    const edge = key === 'Home' ? items[0] : items[items.length - 1];
    edge?.focus();
}

function onListKeyDown(event: KeyboardEvent): void {
    const target = navTarget(event);
    if (!target) {
        return;
    }
    event.preventDefault();
    event.stopPropagation();
    const items = itemElements();
    const at = items.indexOf(target);
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
        stepWithinList(items, event.key, at);
    } else {
        focusEdge(items, event.key);
    }
}

// A new item or a stored audio choice changes the switchable list without
// a store update, so the menu re-reads on those too.
watch(
    [
        switchable.published,
        switchable.selectedId,
        unavailable.published,
        captionMenu,
        secondaryCaptionLabel,
    ],
    () => refresh(),
);

onMounted(() => {
    store = findPlayerStore(rootRef.value);
    if (store) {
        try {
            unsubscribe = store.subscribe(refresh);
        } catch (error) {
            console.error('[skin-track-menu] subscribing to the store failed', error);
            unsubscribe = null;
        }
    }
    refresh();
});

onBeforeUnmount(() => {
    try {
        unsubscribe?.();
    } catch (error) {
        console.error('[skin-track-menu] store unsubscribe failed on unmount', error);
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
                            <span v-if="entry.language" class="text-[10px] uppercase opacity-60">{{
                                entry.language
                            }}</span>
                            <span
                                v-if="formatOf(entry)"
                                :class="[
                                    'rounded border px-1 text-[10px] leading-4',
                                    formatToneClass(formatOf(entry) ?? ''),
                                ]"
                                >{{ (formatOf(entry) ?? '').toUpperCase() }}</span
                            >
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
                            <span v-if="entry.language" class="text-[10px] uppercase opacity-60">{{
                                entry.language
                            }}</span>
                            <span
                                v-if="formatOf(entry)"
                                :class="[
                                    'rounded border px-1 text-[10px] leading-4',
                                    formatToneClass(formatOf(entry) ?? ''),
                                ]"
                                >{{ (formatOf(entry) ?? '').toUpperCase() }}</span
                            >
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

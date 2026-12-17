<!-- Settings button + menu (quality, audio, speed, captions rows with hints, sliding submenus with
radio groups). Search + empty states for audio and captions lists are kept via SkinTrackMenu. -->
<script setup lang="ts">
import { guarded } from '@bakawatch/shared/utils/guard.ts';
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import { UiSeparator } from '@bakawatch/ui/components/separator/index.ts';
import {
    Captions,
    CaseSensitive,
    ChevronLeft,
    ChevronRight,
    Gauge,
    Mic,
    Settings,
    SlidersHorizontal,
} from '@lucide/vue';
import { type VideoPlayerStore, selectQuality } from '@videojs/html';
import { type Component, computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';

import { isMenuNavKey, menuFocusIndex } from '../../menu-focus';
import { usePlaybackRateSender, usePlaybackRights } from '../../playback-rights';
import { secondaryCaptionLabel } from '../../second-caption';
import { settingsMenuLayoutClasses } from './settingsMenuLayout';
import SkinRadioList from './SkinRadioList.vue';
import SkinTooltip from './SkinTooltip.vue';
import SkinTrackMenu from './SkinTrackMenu.vue';
import { findPlayerStore, selectSpeedAction } from './usePlayerSkin';
import { usePopupSize } from './usePopupSize';
import { useSettingsState } from './useSettingsState';

const { compact = false } = defineProps<{ compact?: boolean }>();
const emit = defineEmits<(e: 'open-change', open: boolean) => void>();

const rootRef = ref<HTMLSpanElement | null>(null);
let store: VideoPlayerStore | null = null;
const open = ref(false);
// Speed is a synced setting: viewers without playback rights do not see its row.
const canControl = usePlaybackRights();
const sendRate = usePlaybackRateSender();
const submenu = ref<'' | SubName>('');
// Page changes slide in the direction of travel: forward (into a submenu) moves left,
// back moves right. Each view fades as it slides.
const viewDirection = ref<'forward' | 'back'>('forward');
const viewSlide = computed(() =>
    viewDirection.value === 'forward'
        ? { enterFrom: 'opacity-0 translate-x-6', leaveTo: 'opacity-0 -translate-x-6' }
        : { enterFrom: 'opacity-0 -translate-x-6', leaveTo: 'opacity-0 translate-x-6' },
);
const menuRef = ref<HTMLDivElement | null>(null);
const {
    qualityValue,
    qualityHint,
    qualityFromStreams,
    applyStreamQuality,
    hasQuality,
    hasAudio,
    audioHint,
    hasCaptions,
    captionsHint,
    speedValue,
    speedHint,
    refresh: refreshState,
    qualityItems,
    speedItems,
} = useSettingsState();
let unsubscribe: (() => void) | null = null;
usePopupSize(menuRef);

// The submenu rows, in menu order. A row is listed only when its view has content.
type SubName = 'quality' | 'audio' | 'speed' | 'captions' | 'second';
interface SubRow {
    hint: string;
    icon: Component;
    label: string;
    name: SubName;
    show: boolean;
}
const allRows = computed((): SubRow[] => [
    {
        hint: qualityHint.value,
        icon: SlidersHorizontal,
        label: 'Quality',
        name: 'quality',
        show: hasQuality.value,
    },
    {
        hint: audioHint.value,
        icon: Mic,
        label: 'Audio',
        name: 'audio',
        show: hasAudio.value,
    },
    {
        hint: speedHint.value,
        icon: Gauge,
        label: 'Speed',
        name: 'speed',
        show: canControl.value,
    },
    {
        hint: captionsHint.value,
        icon: Captions,
        label: 'Captions',
        name: 'captions',
        show: hasCaptions.value,
    },
    {
        hint: secondaryCaptionLabel.value ?? 'Off',
        icon: Captions,
        label: 'Second subtitles',
        name: 'second',
        show: hasCaptions.value,
    },
]);
const rootRows = computed(() => allRows.value.filter((row) => row.show));
const subTitle = computed(() => allRows.value.find((row) => row.name === submenu.value)?.label);

watch(open, async (value) => {
    emit('open-change', value);
    if (!value) {
        submenu.value = '';
    } else {
        await nextTick();
        const first = menuRef.value?.querySelector<HTMLElement>('[data-menu-item]');
        first?.focus();
    }
});

function toggleMenu(): void {
    attachStore();
    open.value = !open.value;
}

function closeMenu(): void {
    open.value = false;
}

// The style dialog lives in the skin root (it must stay inside for
// fullscreen); ask it to open via a bubbling event, then close the menu.
function openSubtitleStyle(): void {
    const skinRoot = rootRef.value?.closest('.video-skin-root');
    open.value = false;
    // A skin root that is gone leaves the menu closed, which is already the case.
    guarded(
        'SkinSettingsMenu.openSubtitleStyle:',
        () =>
            skinRoot?.dispatchEvent(new CustomEvent('skin:open-subtitle-style', { bubbles: true })),
        undefined,
    );
}

// Opening a submenu selects nothing: focus stays on the row that was clicked.
function openSub(name: SubName): void {
    viewDirection.value = 'forward';
    submenu.value = name;
}

function goBack(): void {
    viewDirection.value = 'back';
    submenu.value = '';
}

function applyQuality(id: string): void {
    if (qualityFromStreams.value) {
        applyStreamQuality(id);
        return;
    }
    const current = store;
    if (!current) {
        return;
    }
    // The engine is mid-rebuild when this throws; the next pick retries.
    guarded(
        'SkinSettingsMenu.applyQuality:',
        () => selectQuality(current.state)?.selectVideoRendition(id),
        undefined,
    );
}

function selectSpeed(rate: number): void {
    selectSpeedAction(store, rate, canControl.value, sendRate);
}

function onRootKeyDown(event: KeyboardEvent): void {
    if (event.key === 'Escape') {
        event.stopPropagation();
        closeMenu();
    }
}

function handleFocusKey(event: KeyboardEvent, list: HTMLElement[]): boolean {
    if (!isMenuNavKey(event.key)) {
        return false;
    }
    event.preventDefault();
    event.stopPropagation();
    const target = event.target as HTMLElement | null;
    const at = target ? list.indexOf(target) : -1;
    list[menuFocusIndex(event.key, at, list.length)]?.focus();
    return true;
}

function onListKeyDown(event: KeyboardEvent, items: () => HTMLElement[]): void {
    if (handleFocusKey(event, items())) {
        return;
    }
    if (event.key === 'Escape') {
        event.stopPropagation();
        goBack();
    }
}

const ROOT_ITEMS = '.skin-menu-root [data-menu-item]';
const SUB_ITEMS = '[aria-label="Settings submenu"] [data-menu-item]';

function itemsIn(selector: string): HTMLElement[] {
    return [...(menuRef.value?.querySelectorAll<HTMLElement>(selector) ?? [])];
}

function onDocumentPointerDown(event: PointerEvent): void {
    if (!open.value) {
        return;
    }
    const target = event.target as Node | null;
    if (target && !rootRef.value?.contains(target)) {
        closeMenu();
    }
}

// The player's store is set when its custom element upgrades, which can be after this skin
// mounts; attach as soon as it exists (on mount, and again whenever the menu opens).
function attachStore(): void {
    if (store) {
        return;
    }
    store = findPlayerStore(rootRef.value);
    if (!store) {
        return;
    }
    try {
        unsubscribe = store.subscribe(() => refreshState(store));
    } catch (error) {
        console.error('SkinSettingsMenu.attachStore:', error);
        unsubscribe = null;
    }
    refreshState(store);
}

onMounted(() => {
    attachStore();
    document.addEventListener('pointerdown', onDocumentPointerDown);
});

onBeforeUnmount(() => {
    // Already torn down when this throws.
    guarded('SkinSettingsMenu.unsubscribeStore:', () => unsubscribe?.(), undefined);
    unsubscribe = null;
    document.removeEventListener('pointerdown', onDocumentPointerDown);
});
</script>

<template>
    <span ref="rootRef" class="group skin-anchor">
        <ui-button
            variant="ghost"
            size="icon"
            aria-label="Settings"
            data-testid="skin-settings-trigger"
            :aria-expanded="open"
            class="group/cog skin-settings-menu-trigger rounded-full"
            :class="open ? 'bg-accent text-accent-foreground' : ''"
            @click="toggleMenu"
        >
            <settings
                class="size-4.5 transition-transform duration-150 ease-in-out group-aria-expanded/cog:rotate-90"
            />
            <span class="sr-only">Settings</span>
        </ui-button>
        <skin-tooltip v-if="!open" label="Settings" />
        <transition
            enter-from-class="opacity-0 scale-95 blur-xs"
            leave-to-class="opacity-0 scale-95 blur-xs"
        >
            <div
                v-if="open"
                ref="menuRef"
                role="menu"
                aria-label="Settings"
                tabindex="-1"
                @keydown="onRootKeyDown"
                :class="[
                    'skin-settings-menu-popover skin-menu-column rounded-md border frosted p-1 text-popover-foreground shadow-md transition-[opacity,filter,scale] duration-100',
                    ...settingsMenuLayoutClasses(compact),
                ]"
            >
                <transition
                    :enter-from-class="viewSlide.enterFrom"
                    :leave-to-class="viewSlide.leaveTo"
                    enter-active-class="transition-[opacity,translate] duration-250 ease-out"
                    leave-active-class="absolute right-0 top-0 pointer-events-none transition-[opacity,translate] duration-250 ease-out"
                >
                    <div
                        v-if="submenu === ''"
                        key="root"
                        role="menu"
                        aria-label="Settings options"
                        class="skin-menu-root skin-menu-scroll"
                        @keydown="onListKeyDown($event, () => itemsIn(ROOT_ITEMS))"
                    >
                        <ui-button
                            v-for="row in rootRows"
                            :key="row.name"
                            variant="ghost"
                            size="sm"
                            data-menu-item
                            role="menuitem"
                            :data-testid="`settings-row-${row.name}`"
                            class="w-full justify-between font-normal focus:bg-accent focus:text-accent-foreground"
                            @click="openSub(row.name)"
                        >
                            <component :is="row.icon" class="size-4" />
                            <span class="flex-1 text-start">{{ row.label }}</span>
                            <span class="ml-auto inline-flex items-center gap-1 pl-2">
                                <span class="max-w-24 truncate text-muted-foreground">
                                    {{ row.hint }}
                                </span>
                                <chevron-right class="size-3.5" />
                            </span>
                        </ui-button>
                        <ui-button
                            variant="ghost"
                            size="sm"
                            data-menu-item
                            role="menuitem"
                            class="w-full justify-between font-normal focus:bg-accent focus:text-accent-foreground"
                            data-testid="settings-row-subtitle-style"
                            @click="openSubtitleStyle"
                        >
                            <case-sensitive class="size-4" />
                            <span class="flex-1 text-start">Subtitle style</span>
                        </ui-button>
                    </div>
                    <div
                        v-else
                        key="sub"
                        role="menu"
                        aria-label="Settings submenu"
                        class="skin-menu-column"
                        @keydown="onListKeyDown($event, () => itemsIn(SUB_ITEMS))"
                    >
                        <div class="skin-menu-head">
                            <ui-button
                                variant="ghost"
                                size="sm"
                                data-menu-item
                                data-menu-back
                                role="menuitem"
                                class="mb-0.5 w-full justify-start font-normal focus:bg-accent focus:text-accent-foreground"
                                @click="goBack"
                            >
                                <chevron-left class="size-3.5" />
                                <span>{{ subTitle }}</span>
                            </ui-button>
                            <ui-separator class="my-1" />
                        </div>
                        <div v-if="submenu === 'quality'" class="skin-menu-scroll">
                            <skin-radio-list
                                :items="qualityItems"
                                :selected="qualityValue"
                                @select="applyQuality"
                            />
                        </div>
                        <div v-else-if="submenu === 'speed'" class="skin-menu-scroll">
                            <skin-radio-list
                                :items="speedItems"
                                :selected="String(speedValue)"
                                @select="(value: string) => selectSpeed(Number(value))"
                            />
                        </div>
                        <skin-track-menu v-else-if="submenu === 'audio'" kind="audio" />
                        <skin-track-menu v-else-if="submenu === 'captions'" kind="captions" />
                        <skin-track-menu
                            v-else-if="submenu === 'second'"
                            kind="captions"
                            secondary
                        />
                    </div>
                </transition>
            </div>
        </transition>
    </span>
</template>

<style scoped src="./SkinSettingsMenu.css"></style>

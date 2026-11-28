// Settings button + menu (quality, audio, speed, captions rows with hints, // sliding submenus with
radio groups). Search + empty states for audio and // captions lists are kept via SkinTrackMenu.
<script setup lang="ts">
    import {
        selectAudioTrack,
        selectPlaybackRate,
        selectQuality,
        selectTextTrack,
        type VideoPlayerStore,
    } from '@videojs/html';
    import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
    import { usePlaybackRateSender, usePlaybackRights } from '../../../player/playback-rights';
    import SkinIcon from './SkinIcon';
    import SkinRadioList from './SkinRadioList.vue';
    import SkinTooltip from './SkinTooltip.vue';
    import SkinTrackMenu from './SkinTrackMenu.vue';
    import { settingsMenuLayoutClasses } from './settingsMenuLayout';
    import { findPlayerStore, selectSpeedAction } from './usePlayerSkin';
    import { usePopupSize } from './usePopupSize';
    import { useSettingsState } from './useSettingsState';

    withDefaults(defineProps<{ compact?: boolean }>(), {
        compact: false,
    });
    const emit = defineEmits<(e: 'open-change', open: boolean) => void>();

    const rootRef = ref<HTMLSpanElement | null>(null);
    let store: VideoPlayerStore | null = null;
    const open = ref(false);
    // Speed is a synced setting: viewers without playback rights do not see its row.
    const canControl = usePlaybackRights();
    const sendRate = usePlaybackRateSender();
    const submenu = ref<'' | 'quality' | 'audio' | 'speed' | 'captions'>('');
    const menuRef = ref<HTMLDivElement | null>(null);
    const {
        qualityValue,
        qualityHint,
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
    const contentRef = ref<HTMLDivElement | null>(null);
    usePopupSize(menuRef, contentRef);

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
        try {
            skinRoot?.dispatchEvent(new CustomEvent('skin:open-subtitle-style', { bubbles: true }));
        } catch {
            // Skin root gone; the menu is already closed.
        }
    }

    // Opening a submenu selects nothing: focus stays on the row that was clicked.
    function openSub(name: 'quality' | 'audio' | 'speed' | 'captions'): void {
        submenu.value = name;
    }

    function goBack(): void {
        submenu.value = '';
    }

    function applyQuality(id: string): void {
        if (!store) {
            return;
        }
        try {
            selectQuality(store.state)?.selectVideoRendition(id);
        } catch {
            // Engine mid-rebuild.
        }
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

    function onListKeyDown(event: KeyboardEvent, items: () => HTMLElement[]): void {
        const list = items();
        const target = event.target as HTMLElement | null;
        const at = target ? list.indexOf(target) : -1;
        if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
            event.preventDefault();
            event.stopPropagation();
            if (list.length === 0) {
                return;
            }
            const next =
                event.key === 'ArrowDown'
                    ? list[(at + 1 + list.length) % list.length]
                    : list[(at - 1 + list.length) % list.length];
            next?.focus();
        } else if (event.key === 'Home' || event.key === 'End') {
            event.preventDefault();
            event.stopPropagation();
            const edge = event.key === 'Home' ? list[0] : list[list.length - 1];
            edge?.focus();
        } else if (event.key === 'Escape') {
            event.stopPropagation();
            goBack();
        }
    }

    function rootItems(): HTMLElement[] {
        return [
            ...(menuRef.value?.querySelectorAll<HTMLElement>('.skin-menu-root [data-menu-item]') ??
                []),
        ];
    }

    function subItems(): HTMLElement[] {
        return [
            ...(menuRef.value?.querySelectorAll<HTMLElement>('.skin-submenu [data-menu-item]') ??
                []),
        ];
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
        } catch {
            unsubscribe = null;
        }
        refreshState(store);
    }

    onMounted(() => {
        attachStore();
        document.addEventListener('pointerdown', onDocumentPointerDown);
    });

    onBeforeUnmount(() => {
        try {
            unsubscribe?.();
        } catch {
            // Already torn down.
        }
        unsubscribe = null;
        document.removeEventListener('pointerdown', onDocumentPointerDown);
    });
</script>

<template>
    <span ref="rootRef" class="group skin-anchor">
        <button
            type="button"
            aria-label="Settings"
            :aria-expanded="open"
            class="skin-settings-menu-trigger group/cog skin-ctrl-btn"
            :class="open ? 'bg-skin-surface' : 'bg-transparent'"
            @click="toggleMenu"
        >
            <skin-icon
                name="gear"
                class="skin-settings-menu-trigger-icon group-aria-expanded/cog:rotate-90"
            />
            <span class="sr-only">Settings</span>
        </button>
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
                :class="['skin-settings-menu-popover', ...settingsMenuLayoutClasses(compact)]"
            >
                <div ref="contentRef" class="relative flex min-h-0 flex-auto flex-col p-1">
                    <transition
                        enter-from-class="opacity-0 translate-x-3"
                        leave-to-class="opacity-0 -translate-x-3"
                        leave-active-class="absolute inset-x-0 top-0 pointer-events-none"
                    >
                        <div
                            v-if="submenu === ''"
                            key="root"
                            role="menu"
                            aria-label="Settings options"
                            class="skin-menu-root skin-view-scroll"
                            @keydown="onListKeyDown($event, rootItems)"
                        >
                            <button
                                v-if="hasQuality"
                                type="button"
                                data-menu-item
                                role="menuitem"
                                class="skin-menu-item"
                                @click="openSub('quality')"
                            >
                                <skin-icon name="switches" class="skin-menu-icon size-4.5" />
                                <span class="flex-1">Quality</span>
                                <span class="skin-menu-tail">
                                    <span class="skin-menu-hint">{{ qualityHint }}</span>
                                    <skin-icon name="chevron" class="skin-menu-icon size-3.5" />
                                </span>
                            </button>
                            <button
                                v-if="hasAudio"
                                type="button"
                                data-menu-item
                                role="menuitem"
                                class="skin-menu-item"
                                @click="openSub('audio')"
                            >
                                <skin-icon name="speech" class="skin-menu-icon size-4.5" />
                                <span class="flex-1">Audio</span>
                                <span class="skin-menu-tail">
                                    <span class="skin-menu-hint">{{ audioHint }}</span>
                                    <skin-icon name="chevron" class="skin-menu-icon size-3.5" />
                                </span>
                            </button>
                            <button
                                v-if="canControl"
                                type="button"
                                data-menu-item
                                role="menuitem"
                                class="skin-menu-item"
                                @click="openSub('speed')"
                            >
                                <skin-icon name="speed" class="skin-menu-icon size-4.5" />
                                <span class="flex-1">Speed</span>
                                <span class="skin-menu-tail">
                                    <span class="skin-menu-hint">{{ speedHint }}</span>
                                    <skin-icon name="chevron" class="skin-menu-icon size-3.5" />
                                </span>
                            </button>
                            <button
                                v-if="hasCaptions"
                                type="button"
                                data-menu-item
                                role="menuitem"
                                class="skin-menu-item"
                                @click="openSub('captions')"
                            >
                                <skin-icon name="captions-off" class="skin-menu-icon size-4.5" />
                                <span class="flex-1">Captions</span>
                                <span class="skin-menu-tail">
                                    <span class="skin-menu-hint">{{ captionsHint }}</span>
                                    <skin-icon name="chevron" class="skin-menu-icon size-3.5" />
                                </span>
                            </button>
                            <button
                                type="button"
                                data-menu-item
                                role="menuitem"
                                class="skin-menu-item"
                                @click="openSubtitleStyle"
                            >
                                <skin-icon name="type" class="skin-menu-icon size-4.5" />
                                <span class="flex-1">Subtitle style</span>
                            </button>
                        </div>
                        <div
                            v-else
                            key="sub"
                            role="menu"
                            aria-label="Settings submenu"
                            class="skin-submenu"
                            @keydown="onListKeyDown($event, subItems)"
                        >
                            <div class="skin-submenu-head">
                                <button
                                    type="button"
                                    data-menu-item
                                    data-menu-back
                                    role="menuitem"
                                    class="skin-settings-menu-back"
                                    @click="goBack"
                                >
                                    <skin-icon
                                        name="chevron"
                                        class="skin-menu-icon size-3.5 rotate-180"
                                    />
                                    <span>{{
                                        submenu === 'quality'
                                            ? 'Quality'
                                            : submenu === 'audio'
                                              ? 'Audio'
                                              : submenu === 'speed'
                                                ? 'Speed'
                                                : 'Captions'
                                    }}</span>
                                </button>
                                <span class="skin-settings-menu-divider" />
                            </div>
                            <div v-if="submenu === 'quality'" class="skin-view-scroll">
                                <skin-radio-list
                                    :items="qualityItems"
                                    :selected="qualityValue"
                                    @select="applyQuality"
                                />
                            </div>
                            <div v-else-if="submenu === 'speed'" class="skin-view-scroll">
                                <skin-radio-list
                                    :items="speedItems"
                                    :selected="String(speedValue)"
                                    @select="(value: string) => selectSpeed(Number(value))"
                                />
                            </div>
                            <skin-track-menu
                                v-else-if="submenu === 'audio'"
                                kind="audio"
                                class="skin-view-fill"
                            />
                            <skin-track-menu
                                v-else-if="submenu === 'captions'"
                                kind="captions"
                                class="skin-view-fill"
                            />
                        </div>
                    </transition>
                </div>
            </div>
        </transition>
    </span>
</template>

<style scoped>
    @reference "../../../style.css";

    .skin-settings-menu-trigger {
        @apply cursor-pointer text-inherit hover:bg-skin-surface-hover hover:text-current;
    }

    .skin-settings-menu-trigger-icon {
        @apply block size-4.5 drop-shadow-skin-icon transition-transform duration-150 ease-in-out;
    }

    .skin-settings-menu-popover {
        @apply absolute bottom-[calc(100%+12px)] left-1/2 flex max-h-56 min-w-44 flex-col overflow-hidden rounded-[12px] border-0 bg-skin-surface text-white shadow-skin-popover backdrop-blur-lg backdrop-saturate-125 transition-[opacity,filter,scale,width,height] duration-[100ms,100ms,100ms,250ms,250ms];
    }

    .skin-settings-menu-back {
        @apply mb-0.5 flex cursor-pointer items-center gap-1.5 rounded-[8px] px-2 py-1.5 text-start leading-5 whitespace-nowrap outline-2 -outline-offset-2 outline-transparent transition-[background-color,color] duration-150 hover:bg-skin-surface-hover focus:bg-skin-surface-focus focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white;
    }

    .skin-settings-menu-divider {
        @apply my-1 block border-b border-skin-edge shadow-skin-divider;
    }

    /* A submenu is a column: the head (back row and divider) stays put, and the list below
       it is the only part that scrolls. Parts use a content basis (flex-auto, not flex-1's
       zero basis) so the popover's natural height, which usePopupSize measures, counts them. */
    .skin-submenu {
        @apply flex min-h-0 flex-auto flex-col;
    }

    .skin-submenu-head {
        @apply flex-none;
    }

    .skin-view-scroll {
        @apply min-h-0 flex-auto overflow-y-auto;
    }

    .skin-view-fill {
        @apply min-h-0 flex-auto;
    }

    /* Compact (player under 360 px): narrower popover and tighter, smaller rows. */
    .skin-settings-menu-compact.skin-settings-menu-popover {
        @apply min-w-36;
    }

    .skin-settings-menu-compact :deep(.skin-menu-item),
    .skin-settings-menu-compact .skin-settings-menu-back {
        @apply gap-1 px-1.5 py-1 text-xs;
    }
</style>

// Settings button + menu (quality, audio, speed, captions rows with hints, // sliding submenus with
radio groups). Search + empty states for audio and // captions lists are kept from SYNC-154/156 via
SkinTrackMenu.
<script setup lang="ts">
    import {
        selectAudioTrack,
        selectPlaybackRate,
        selectQuality,
        selectTextTrack,
        type VideoPlayerStore,
    } from '@videojs/html';
    import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
    import SkinIcon from './SkinIcon';
    import SkinRadioList from './SkinRadioList.vue';
    import SkinTooltip from './SkinTooltip.vue';
    import SkinTrackMenu from './SkinTrackMenu.vue';
    import { findPlayerStore, setPlaybackRateAction } from './usePlayerSkin';
    import { usePopupSize } from './usePopupSize';
    import { useSettingsState } from './useSettingsState';

    const props = withDefaults(defineProps<{ compact?: boolean; tiny?: boolean }>(), {
        compact: false,
        tiny: false,
    });
    const emit = defineEmits<(e: 'open-change', open: boolean) => void>();

    const rootRef = ref<HTMLSpanElement | null>(null);
    let store: VideoPlayerStore | null = null;
    const open = ref(false);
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

    async function openSub(name: 'quality' | 'audio' | 'speed' | 'captions'): Promise<void> {
        submenu.value = name;
        await nextTick();
        const first = menuRef.value?.querySelectorAll<HTMLElement>(
            '.skin-submenu:not(.hidden) [data-menu-item]',
        )[0];
        if (first instanceof HTMLElement) {
            first.focus();
        }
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
        setPlaybackRateAction(store, rate);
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

    void props.compact;
    void props.tiny;
</script>

<template>
    <span v-if="!tiny" ref="rootRef" class="group relative inline-flex">
        <button
            type="button"
            aria-label="Settings"
            :aria-expanded="open"
            class="group/cog media-button video-controls-settings-button grid h-9 w-9 shrink-0 cursor-pointer touch-manipulation place-items-center rounded-[99px] border-0 p-0 text-inherit outline-2 outline-transparent -outline-offset-2 transition-[background-color,color,outline-offset,scale] duration-150 ease-[cubic-bezier(0,0,0.2,1)] select-none hover:bg-[#ffffff1a] hover:text-current focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white active:scale-[0.97]"
            :class="open ? 'bg-[#ffffff1a]' : 'bg-transparent'"
            @click="toggleMenu"
        >
            <skin-icon
                name="gear"
                class="media-button-icon block h-[18px] w-[18px] drop-shadow-[0_1px_0_rgb(0_0_0/0.15)] transition-transform duration-150 ease-[cubic-bezier(0.4,0,0.2,1)] group-aria-expanded/cog:rotate-90"
            />
            <span class="sr-only">Settings</span>
        </button>
        <skin-tooltip v-if="!open" label="Settings" />
        <transition
            enter-from-class="opacity-0 scale-95 blur-[4px]"
            leave-to-class="opacity-0 scale-95 blur-[4px]"
        >
            <div
                v-if="open"
                ref="menuRef"
                role="menu"
                aria-label="Settings"
                tabindex="-1"
                @keydown="onRootKeyDown"
                class="media-menu-popup absolute bottom-[calc(100%+12px)] left-1/2 z-50 max-h-[224px] min-w-[176px] overflow-hidden rounded-[12px] border-0 bg-[#ffffff1a] text-white shadow-[0_0_0_1px_#0000001a,0_1px_3px_0_#00000026,0_1px_2px_-1px_#00000026,inset_0_1px_0_0_#ffffff1a,inset_0_0_0_1px_#ffffff0d] backdrop-blur-[16px] backdrop-saturate-[125%] transition-[opacity,filter,scale,width,height] [transition-duration:100ms,100ms,100ms,250ms,250ms]"
            >
                <div ref="contentRef" class="relative max-h-[216px] overflow-y-auto">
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
                            class="skin-menu-root media-menu-content flex flex-col gap-0.5 transition-[opacity,translate] duration-[250ms] ease-[cubic-bezier(0,0,0.2,1)]"
                            @keydown="onListKeyDown($event, rootItems)"
                        >
                            <button
                                v-if="hasQuality"
                                type="button"
                                data-menu-item
                                role="menuitem"
                                class="flex cursor-pointer items-center justify-between gap-1.5 rounded-[8px] px-2 py-1.5 leading-5 text-start whitespace-nowrap tabular-nums outline-2 outline-transparent -outline-offset-2 transition-[background-color,color] duration-150 hover:bg-[#ffffff1a] focus:bg-[#ffffff1a] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white"
                                @click="openSub('quality')"
                            >
                                <skin-icon
                                    name="switches"
                                    class="block h-[18px] w-[18px] shrink-0 drop-shadow-[0_1px_0_rgb(0_0_0/0.15)]"
                                />
                                <span class="flex-1">Quality</span>
                                <span class="ml-auto inline-flex items-center gap-1 pl-2">
                                    <span
                                        class="max-w-[96px] overflow-hidden text-ellipsis whitespace-nowrap opacity-65"
                                        >{{
                                            qualityHint
                                        }}</span
                                    >
                                    <skin-icon
                                        name="chevron"
                                        class="block h-[14px] w-[14px] shrink-0 drop-shadow-[0_1px_0_rgb(0_0_0/0.15)]"
                                    />
                                </span>
                            </button>
                            <button
                                v-if="hasAudio"
                                type="button"
                                data-menu-item
                                role="menuitem"
                                class="flex cursor-pointer items-center justify-between gap-1.5 rounded-[8px] px-2 py-1.5 leading-5 text-start whitespace-nowrap tabular-nums outline-2 outline-transparent -outline-offset-2 transition-[background-color,color] duration-150 hover:bg-[#ffffff1a] focus:bg-[#ffffff1a] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white"
                                @click="openSub('audio')"
                            >
                                <skin-icon
                                    name="speech"
                                    class="block h-[18px] w-[18px] shrink-0 drop-shadow-[0_1px_0_rgb(0_0_0/0.15)]"
                                />
                                <span class="flex-1">Audio</span>
                                <span class="ml-auto inline-flex items-center gap-1 pl-2">
                                    <span
                                        class="max-w-[96px] overflow-hidden text-ellipsis whitespace-nowrap opacity-65"
                                        >{{
                                            audioHint
                                        }}</span
                                    >
                                    <skin-icon
                                        name="chevron"
                                        class="block h-[14px] w-[14px] shrink-0 drop-shadow-[0_1px_0_rgb(0_0_0/0.15)]"
                                    />
                                </span>
                            </button>
                            <button
                                type="button"
                                data-menu-item
                                role="menuitem"
                                class="flex cursor-pointer items-center justify-between gap-1.5 rounded-[8px] px-2 py-1.5 leading-5 text-start whitespace-nowrap tabular-nums outline-2 outline-transparent -outline-offset-2 transition-[background-color,color] duration-150 hover:bg-[#ffffff1a] focus:bg-[#ffffff1a] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white"
                                @click="openSub('speed')"
                            >
                                <skin-icon
                                    name="speed"
                                    class="block h-[18px] w-[18px] shrink-0 drop-shadow-[0_1px_0_rgb(0_0_0/0.15)]"
                                />
                                <span class="flex-1">Speed</span>
                                <span class="ml-auto inline-flex items-center gap-1 pl-2">
                                    <span
                                        class="max-w-[96px] overflow-hidden text-ellipsis whitespace-nowrap opacity-65"
                                        >{{
                                            speedHint
                                        }}</span
                                    >
                                    <skin-icon
                                        name="chevron"
                                        class="block h-[14px] w-[14px] shrink-0 drop-shadow-[0_1px_0_rgb(0_0_0/0.15)]"
                                    />
                                </span>
                            </button>
                            <button
                                v-if="hasCaptions"
                                type="button"
                                data-menu-item
                                role="menuitem"
                                class="flex cursor-pointer items-center justify-between gap-1.5 rounded-[8px] px-2 py-1.5 leading-5 text-start whitespace-nowrap tabular-nums outline-2 outline-transparent -outline-offset-2 transition-[background-color,color] duration-150 hover:bg-[#ffffff1a] focus:bg-[#ffffff1a] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white"
                                @click="openSub('captions')"
                            >
                                <skin-icon
                                    name="captions-off"
                                    class="block h-[18px] w-[18px] shrink-0 drop-shadow-[0_1px_0_rgb(0_0_0/0.15)]"
                                />
                                <span class="flex-1">Captions</span>
                                <span class="ml-auto inline-flex items-center gap-1 pl-2">
                                    <span
                                        class="max-w-[96px] overflow-hidden text-ellipsis whitespace-nowrap opacity-65"
                                        >{{
                                            captionsHint
                                        }}</span
                                    >
                                    <skin-icon
                                        name="chevron"
                                        class="block h-[14px] w-[14px] shrink-0 drop-shadow-[0_1px_0_rgb(0_0_0/0.15)]"
                                    />
                                </span>
                            </button>
                        </div>
                        <div
                            v-else
                            key="sub"
                            role="menu"
                            aria-label="Settings submenu"
                            class="skin-submenu media-menu-content flex flex-col gap-0.5 transition-[opacity,translate] duration-[250ms] ease-[cubic-bezier(0,0,0.2,1)]"
                            @keydown="onListKeyDown($event, subItems)"
                        >
                            <button
                                type="button"
                                data-menu-item
                                role="menuitem"
                                class="mb-0.5 flex cursor-pointer items-center gap-1.5 rounded-[8px] px-2 py-1.5 leading-5 text-start whitespace-nowrap outline-2 outline-transparent -outline-offset-2 transition-[background-color,color] duration-150 hover:bg-[#ffffff1a] focus:bg-[#ffffff1a] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white"
                                @click="goBack"
                            >
                                <skin-icon
                                    name="chevron"
                                    class="block h-[14px] w-[14px] shrink-0 rotate-180 drop-shadow-[0_1px_0_rgb(0_0_0/0.15)]"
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
                            <span
                                class="my-1 block border-b border-[#0000001a] shadow-[0_1px_0_0_#ffffff13]"
                            />
                            <skin-radio-list
                                v-if="submenu === 'quality'"
                                :items="qualityItems"
                                :selected="qualityValue"
                                @select="applyQuality"
                            />
                            <skin-radio-list
                                v-else-if="submenu === 'speed'"
                                :items="speedItems"
                                :selected="String(speedValue)"
                                @select="(value: string) => selectSpeed(Number(value))"
                            />
                            <skin-track-menu v-else-if="submenu === 'audio'" kind="audio" />
                            <skin-track-menu v-else-if="submenu === 'captions'" kind="captions" />
                        </div>
                    </transition>
                </div>
            </div>
        </transition>
    </span>
</template>

// Center play / seek cluster. On fine pointers only the big play button // shows (and only before
playback starts); on coarse pointers the seek // buttons join it once started. Mirrors the packaged
visibility rules.
<script setup lang="ts">
    import { selectPlayback, type VideoPlayerStore } from '@videojs/html';
    import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
    import SkinIcon from './SkinIcon';
    import SkinPlayButton from './SkinPlayButton.vue';
    import { findPlayerStore, SEEK_STEP, seekByAction } from './usePlayerSkin';

    const props = withDefaults(
        defineProps<{
            visible?: boolean;
            menuOpen?: boolean;
            coarse?: boolean;
            compact?: boolean;
        }>(),
        {
            visible: true,
            menuOpen: false,
            coarse: false,
            compact: false,
        },
    );

    const rootRef = ref<HTMLDivElement | null>(null);
    let store: VideoPlayerStore | null = null;
    const started = ref(false);
    const buffering = ref(false);
    let unsubscribe: (() => void) | null = null;

    function refresh(): void {
        if (!store) {
            return;
        }
        try {
            const playback = selectPlayback(store.state);
            started.value = playback?.started ?? false;
            buffering.value = playback?.waiting ?? false;
        } catch {
            // Engine mid-rebuild.
        }
    }

    // The big play button is shown only until the first playback starts; afterwards the centre
    // carries no white button (pause and resume are shown by the translucent notification).
    const showPlay = computed(() => !started.value || props.coarse);

    // Centre cluster shows while the play button is wanted and the video is not buffering.
    const centerShown = computed(() => showPlay.value && !buffering.value);

    function seekBackward(): void {
        seekByAction(store, -SEEK_STEP);
    }

    function seekForward(): void {
        seekByAction(store, SEEK_STEP);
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
    <div ref="rootRef" class="contents">
        <div
            class="pointer-events-none absolute top-1/2 left-1/2 z-30 flex -translate-1/2 items-center gap-6 transition-[filter,opacity,scale] duration-50 ease-out"
            :class="
                centerShown
                    ? 'opacity-100 scale-100'
                    : 'scale-95 opacity-0 pointer-fine:duration-150 pointer-fine:blur-sm'
            "
        >
            <button
                v-if="coarse"
                type="button"
                aria-label="Seek backward 10 seconds"
                class="pointer-events-auto grid size-9 cursor-pointer touch-manipulation place-items-center rounded-full border-0 bg-[rgb(0,0,0,0.35)] p-0 text-white outline-2 -outline-offset-2 outline-transparent backdrop-blur-sm transition-[background-color,color,outline-offset,scale] duration-150 ease-out select-none hover:bg-[#ffffff1a] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white active:scale-97"
                @click="seekBackward"
            >
                <span class="relative grid">
                    <skin-icon
                        name="seek"
                        class="block size-4.5 -scale-x-100 drop-shadow-[0_1px_0_rgb(0_0_0/0.15)]"
                    />
                    <span
                        class="absolute -bottom-0.75 -left-px text-[9px] font-medium tracking-tighter tabular-nums"
                        >10</span
                    >
                </span>
            </button>
            <skin-play-button
                center
                :compact="compact"
                :class="centerShown ? 'pointer-events-auto' : 'pointer-events-none'"
            />
            <button
                v-if="coarse"
                type="button"
                aria-label="Seek forward 10 seconds"
                class="pointer-events-auto grid size-9 cursor-pointer touch-manipulation place-items-center rounded-full border-0 bg-[rgb(0,0,0,0.35)] p-0 text-white outline-2 -outline-offset-2 outline-transparent backdrop-blur-sm transition-[background-color,color,outline-offset,scale] duration-150 ease-out select-none hover:bg-[#ffffff1a] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white active:scale-97"
                @click="seekForward"
            >
                <span class="relative grid">
                    <skin-icon
                        name="seek"
                        class="block size-4.5 drop-shadow-[0_1px_0_rgb(0_0_0/0.15)]"
                    />
                    <span
                        class="absolute -right-px bottom-[-3px] text-[9px] font-medium tracking-tighter tabular-nums"
                        >10</span
                    >
                </span>
            </button>
        </div>
    </div>
</template>

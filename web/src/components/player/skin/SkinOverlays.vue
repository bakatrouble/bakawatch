// Poster image, buffering spinner, error dialog and title. Visibility // mirrors the packaged
overlays; the spinner uses the shared spin animation.
<script setup lang="ts">
    import {
        selectError,
        selectMetadata,
        selectPlayback,
        type VideoPlayerStore,
    } from '@videojs/html';
    import { onBeforeUnmount, onMounted, ref } from 'vue';
    import SkinIcon from './SkinIcon';
    import { findPlayerStore } from './usePlayerSkin';

    const rootRef = ref<HTMLDivElement | null>(null);
    let store: VideoPlayerStore | null = null;
    const poster = ref('');
    const title = ref('');
    const waiting = ref(false);
    const started = ref(false);
    const errorTitle = ref('');
    const errorMessage = ref('');
    let unsubscribe: (() => void) | null = null;

    const ERROR_TITLES: Record<string, string> = {
        aborted: 'You stopped media playback before it finished.',
        network: 'This media could not be loaded due to a network or server issue.',
        decode: 'This media could not be played. It may be corrupted, or your browser may not support its format.',
        source: 'This media could not be loaded. It may be unavailable, or your browser may not support its format.',
        encrypted: 'This media could not be played because it could not be decrypted.',
        unplayable: 'This media is unsupported by the player.',
    };

    function refresh(): void {
        if (!store) {
            return;
        }
        try {
            const playback = selectPlayback(store.state);
            waiting.value = playback?.waiting ?? false;
            started.value = playback?.started ?? false;
            const meta = selectMetadata(store.state);
            poster.value = meta?.poster ?? '';
            title.value = meta?.title ?? '';
            const err = selectError(store.state)?.error;
            if (err && typeof err === 'object') {
                const code = (err as { code?: unknown }).code;
                const message = (err as { message?: unknown }).message;
                errorTitle.value = 'Something went wrong.';
                errorMessage.value =
                    (typeof code === 'string' && ERROR_TITLES[code]) ||
                    (typeof message === 'string' && message !== ''
                        ? message
                        : 'An unexpected error occurred.');
            } else if (typeof err === 'string' && err !== '') {
                errorTitle.value = 'Something went wrong.';
                errorMessage.value = err;
            } else {
                errorTitle.value = '';
                errorMessage.value = '';
            }
        } catch {
            // Engine mid-rebuild.
        }
    }

    function dismissError(): void {
        if (!store) {
            return;
        }
        try {
            selectError(store.state)?.dismissError();
        } catch {
            // Engine mid-rebuild.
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
    <div ref="rootRef" class="contents">
        <div v-if="poster !== ''" class="media-poster pointer-events-none absolute inset-0 z-[5]">
            <img
                :src="poster"
                alt=""
                decoding="async"
                class="media-poster-image block h-full w-full object-contain"
            >
        </div>
        <div
            v-if="waiting"
            class="media-buffering-indicator pointer-events-none absolute inset-0 z-30 grid place-items-center"
            role="status"
            aria-label="Loading"
        >
            <span
                class="grid h-16 w-16 place-items-center rounded-full bg-[rgb(0,0,0,0.35)] backdrop-blur-[8px]"
            >
                <skin-icon
                    name="spinner"
                    class="block h-[18px] w-[18px] animate-spin text-white drop-shadow-[0_1px_0_#00000026]"
                />
            </span>
        </div>
        <div
            v-if="errorMessage !== ''"
            class="media-dialog-root absolute inset-0 z-40 grid place-items-center p-6"
            role="alertdialog"
            aria-modal="true"
            :aria-label="errorTitle"
        >
            <div
                class="media-dialog-backdrop absolute inset-0 bg-black/60 backdrop-blur-[16px] backdrop-saturate-[125%]"
            />
            <div
                class="media-dialog-popup relative w-[calc(100%-24px)] max-w-[288px] rounded-[28px] bg-[#ffffff1a] p-6 text-white shadow-[0_0_0_1px_#0000001a,0_1px_3px_0_#00000026,0_1px_2px_-1px_#00000026] backdrop-blur-[16px] backdrop-saturate-[125%]"
            >
                <div class="media-dialog-content">
                    <p class="media-dialog-title text-[15px] font-semibold">{{ errorTitle }}</p>
                    <p class="media-dialog-description mt-1 text-[13px] text-white/65">
                        {{ errorMessage }}
                    </p>
                </div>
                <div class="media-dialog-actions mt-4 flex justify-end">
                    <button
                        type="button"
                        class="media-dialog-close cursor-pointer rounded-[99px] bg-white px-4 py-1.5 text-[13px] font-medium text-black outline-2 outline-transparent -outline-offset-2 transition-[background-color] duration-150 hover:bg-white/85 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white"
                        @click="dismissError"
                    >
                        OK
                    </button>
                </div>
            </div>
        </div>
        <div
            v-if="title !== ''"
            class="media-title pointer-events-none absolute top-2 left-4 z-10 max-w-[60%] truncate text-[13px] text-white/85"
        >
            {{ title }}
        </div>
    </div>
</template>

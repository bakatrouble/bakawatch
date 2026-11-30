// Poster image, buffering spinner, error dialog and title. Visibility // mirrors the packaged
overlays; the spinner uses the shared spin animation.
<script setup lang="ts">
    import { LoaderCircle } from '@lucide/vue';
    import {
        selectError,
        selectMetadata,
        selectPlayback,
        type VideoPlayerStore,
    } from '@videojs/html';
    import { onBeforeUnmount, onMounted, ref } from 'vue';
    import { Button as UiButton } from '@/components/ui/button';
    import { Card, CardDescription, CardFooter, CardHeader, CardTitle } from '@/components/ui/card';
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
        <div v-if="poster !== ''" class="pointer-events-none absolute inset-0">
            <img :src="poster" alt="" decoding="async" class="block size-full object-contain">
        </div>
        <div
            v-if="waiting"
            class="pointer-events-none absolute inset-0 grid place-items-center"
            role="status"
            aria-label="Loading"
        >
            <span
                class="grid size-16 place-items-center rounded-full bg-background/80 backdrop-blur-sm"
            >
                <loader-circle class="size-6 animate-spin text-foreground" />
            </span>
        </div>
        <div
            v-if="errorMessage !== ''"
            class="absolute inset-0 grid place-items-center p-6"
            role="alertdialog"
            aria-modal="true"
            :aria-label="errorTitle"
        >
            <div class="absolute inset-0 bg-background/70 backdrop-blur-sm" />
            <card class="relative w-full max-w-72 gap-4 py-6">
                <card-header>
                    <card-title class="text-base">{{ errorTitle }}</card-title>
                    <card-description>{{ errorMessage }}</card-description>
                </card-header>
                <card-footer class="justify-end">
                    <ui-button size="sm" @click="dismissError">OK</ui-button>
                </card-footer>
            </card>
        </div>
        <div
            v-if="title !== ''"
            class="pointer-events-none absolute top-2 left-4 max-w-[60%] truncate text-sm font-medium text-foreground drop-shadow-md"
        >
            {{ title }}
        </div>
    </div>
</template>

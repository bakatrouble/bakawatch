<script setup lang="ts">
    // Shared pointer (SYNC-270) over the player box: other viewers' markers on
    // the picture rect, and this viewer's own hold. Mounted as the box's child,
    // so the box is the parent element and receives the pointer events.
    import { useElementSize } from '@vueuse/core';
    import { computed, ref, watch } from 'vue';
    import { useCursorPointer } from '../../composables/useCursorPointer';
    import { fromNormalized, pictureRect } from '../../player/cursor-point';
    import { useDevicePrefsStore } from '../../stores/device-prefs';
    import type { RemotePointerView } from '../../stores/room-pointers';

    const props = defineProps<{
        // False over the YouTube iframe: no pointer is sent or drawn there.
        native: boolean;
        remotePointers: RemotePointerView[];
    }>();

    const emit =
        defineEmits<(e: 'cursor-point', active: boolean, x?: number, y?: number) => void>();

    const devicePrefs = useDevicePrefsStore();
    const rootRef = ref<HTMLElement | null>(null);
    const box = ref<HTMLElement | null>(null);
    const { width, height } = useElementSize(box);
    const video = ref({ width: 0, height: 0 });

    // The picture's own size: the box is letterboxed around it, and every
    // position maps onto this rect rather than the box.
    const picture = computed(() =>
        pictureRect(width.value, height.value, video.value.width, video.value.height),
    );

    function refreshVideoSize(): void {
        const media = box.value?.querySelector('video');
        if (media) {
            video.value = { width: media.videoWidth, height: media.videoHeight };
        }
    }

    // Media events do not bubble; a capturing listener on the box still sees them.
    watch(
        box,
        (el, previous) => {
            for (const name of ['loadedmetadata', 'resize']) {
                previous?.removeEventListener(name, refreshVideoSize, true);
                el?.addEventListener(name, refreshVideoSize, true);
            }
            refreshVideoSize();
        },
        { immediate: true },
    );

    const { local } = useCursorPointer({
        box,
        enabled: computed(() => props.native && devicePrefs.pointerSharing),
        activation: computed(() => devicePrefs.pointerActivation),
        keyCode: computed(() => devicePrefs.pointerKey),
        rect: () => picture.value,
        send: (active, x, y) => emit('cursor-point', active, x, y),
    });

    // The native cursor hides while this viewer holds the pointer over the picture.
    watch(local, (point) => {
        box.value?.classList.toggle('cursor-hidden', point !== null);
    });

    const markers = computed(() =>
        props.remotePointers.map((pointer) => ({
            ...pointer,
            ...fromNormalized(pointer, picture.value),
        })),
    );
    const localMarker = computed(() =>
        local.value === null ? null : fromNormalized(local.value, picture.value),
    );

    // The box is the parent: resolved once the layer is in the DOM.
    watch(
        rootRef,
        (el) => {
            box.value = el?.parentElement ?? null;
        },
        { immediate: true },
    );
</script>

<template>
    <div ref="rootRef" class="pointer-layer" aria-hidden="true">
        <template v-if="props.native">
            <div
                v-for="marker in markers"
                :key="marker.userId"
                class="pointer-marker"
                :style="{
                    left: `${marker.left}px`,
                    top: `${marker.top}px`,
                    opacity: marker.opacity,
                }"
            >
                <span class="pointer-dot" />
                <span class="pointer-name">{{ marker.name }}</span>
            </div>
            <div
                v-if="localMarker !== null"
                class="pointer-marker"
                :style="{ left: `${localMarker.left}px`, top: `${localMarker.top}px` }"
            >
                <span class="pointer-dot pointer-dot-local" />
            </div>
        </template>
    </div>
</template>

<style scoped>
    @reference "../../style.css";

    .pointer-layer {
        @apply pointer-events-none absolute inset-0 z-1 overflow-hidden;
    }

    .pointer-marker {
        @apply absolute flex -translate-x-1/2 -translate-y-1/2 items-center gap-1 transition-opacity duration-150;
    }

    .pointer-dot {
        @apply block size-3 rounded-full border-2 border-white bg-primary shadow;
    }

    .pointer-dot-local {
        @apply bg-white;
    }

    .pointer-name {
        @apply rounded bg-black/70 px-1.5 py-0.5 text-xs whitespace-nowrap text-white;
    }

    :global(.room-player-box.cursor-hidden),
    :global(.room-player-box.cursor-hidden *) {
        cursor: none;
    }
</style>

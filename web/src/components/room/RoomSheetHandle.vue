<script setup lang="ts">
    // The bottom sheet's grab handle: dragged with useBottomSheet's pointer
    // handlers, which the room page passes in. Sheet mode only (CSS hides it).
    defineProps<{
        grab: {
            pointerdown: (event: PointerEvent) => void;
            pointermove: (event: PointerEvent) => void;
            pointerup: () => void;
            pointercancel: () => void;
        };
    }>();
</script>

<template>
    <div
        class="room-sheet-handle"
        aria-hidden="true"
        @pointerdown="grab.pointerdown"
        @pointermove="grab.pointermove"
        @pointerup="grab.pointerup"
        @pointercancel="grab.pointercancel"
    >
        <span class="room-sheet-grip" />
    </div>
</template>

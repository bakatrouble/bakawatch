<script setup lang="ts">
    // Drag handle on the desktop sidebar's left edge. Dragging left widens the
    // sidebar; the width is stored per device. Arrow keys resize it from the keyboard.
    import { ref } from 'vue';
    import {
        SIDEBAR_WIDTH_MAX,
        SIDEBAR_WIDTH_MIN,
        useDevicePrefsStore,
    } from '../../stores/device-prefs';

    const prefs = useDevicePrefsStore();
    const KEY_STEP_PX = 16;
    const dragging = ref(false);
    let startX = 0;
    let startWidth = 0;

    function onPointerDown(event: PointerEvent): void {
        startX = event.clientX;
        startWidth = prefs.sidebarWidth;
        dragging.value = true;
        (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    }

    function onPointerMove(event: PointerEvent): void {
        if (!dragging.value) {
            return;
        }
        prefs.setSidebarWidth(startWidth - (event.clientX - startX));
    }

    function onPointerUp(event: PointerEvent): void {
        dragging.value = false;
        (event.currentTarget as HTMLElement).releasePointerCapture(event.pointerId);
    }

    function onKeydown(event: KeyboardEvent): void {
        if (event.key === 'ArrowLeft') {
            prefs.setSidebarWidth(prefs.sidebarWidth + KEY_STEP_PX);
        } else if (event.key === 'ArrowRight') {
            prefs.setSidebarWidth(prefs.sidebarWidth - KEY_STEP_PX);
        } else {
            return;
        }
        event.preventDefault();
    }
</script>

<template>
    <!-- biome-ignore lint/a11y/useSemanticElements: a focusable, draggable resize handle; an hr cannot take focus or pointer drags -->
    <div
        class="room-sidebar-resizer"
        :class="dragging ? 'room-sidebar-resizer-active' : ''"
        role="separator"
        aria-orientation="vertical"
        aria-label="Resize sidebar"
        tabindex="0"
        :aria-valuenow="prefs.sidebarWidth"
        :aria-valuemin="SIDEBAR_WIDTH_MIN"
        :aria-valuemax="SIDEBAR_WIDTH_MAX"
        @pointerdown="onPointerDown"
        @pointermove="onPointerMove"
        @pointerup="onPointerUp"
        @pointercancel="onPointerUp"
        @keydown="onKeydown"
    >
        <span class="room-sidebar-resizer-grip" aria-hidden="true" />
    </div>
</template>

// Custom video skin root: media-container plus UI components.
<script setup lang="ts">
  import './registerSkin'
  import SkinCenterControls from './SkinCenterControls.vue'
  import SkinControlBar from './SkinControlBar.vue'
  import SkinFeedback from './SkinFeedback.vue'
  import SkinOverlays from './SkinOverlays.vue'
</script>

<template>
  <!--
    Custom interface (Video.js docs: build-your-own-skin): the player element
    owns the store; this container plus the UI components below are the whole
    interface. The default slot carries the media element from VideoJsPlayer.
  -->
  <media-container
    class="media-skin media-container video-skin block h-full w-full"
    data-theme="default"
    data-preset="video"
  >
    <slot />
    <skin-overlays />
    <media-controls>
      <skin-center-controls />
      <skin-control-bar />
    </media-controls>
    <skin-feedback />
  </media-container>
</template>

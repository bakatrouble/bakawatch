// Cast / airplay / PiP / fullscreen buttons.
<script setup lang="ts"></script>
<template>
  <media-controls-group class="video-controls-secondary video-controls-top-controls">
    <media-cast-button class="media-button media-cast-button" id="vjs-iSAklLIk-0-5-trigger">
      <media-icon
        name="cast-enter"
        class="media-button-icon media-cast-button-enter-icon"
      > </media-icon>
      <media-icon
        name="cast-exit"
        class="media-button-icon media-cast-button-exit-icon"
      > </media-icon>
    </media-cast-button>
    <media-tooltip
      trigger="vjs-iSAklLIk-0-5-trigger"
      side="top"
      class="media-popup media-popup-safe-area media-popup-transition media-popup-surface media-tooltip"
    >
      <media-tooltip-label> </media-tooltip-label>
      <media-tooltip-shortcut class="media-tooltip-shortcut"> </media-tooltip-shortcut>
    </media-tooltip>
    <media-airplay-button class="media-button media-airplay-button" id="vjs-iSAklLIk-0-6-trigger">
      <media-icon
        name="airplay-enter"
        class="media-button-icon media-airplay-button-enter-icon"
      > </media-icon>
      <media-icon
        name="airplay-exit"
        class="media-button-icon media-airplay-button-exit-icon"
      > </media-icon>
    </media-airplay-button>
    <media-tooltip
      trigger="vjs-iSAklLIk-0-6-trigger"
      side="top"
      class="media-popup media-popup-safe-area media-popup-transition media-popup-surface media-tooltip"
    >
      <media-tooltip-label> </media-tooltip-label>
      <media-tooltip-shortcut class="media-tooltip-shortcut"> </media-tooltip-shortcut>
    </media-tooltip>
    <media-pip-button class="media-button media-pip-button" id="vjs-iSAklLIk-0-7-trigger">
      <media-icon
        name="pip-enter"
        class="media-button-icon media-pip-button-enter-icon"
      > </media-icon>
      <media-icon
        name="pip-exit"
        class="media-button-icon media-pip-button-exit-icon"
      > </media-icon>
    </media-pip-button>
    <media-tooltip
      trigger="vjs-iSAklLIk-0-7-trigger"
      side="top"
      class="media-popup media-popup-safe-area media-popup-transition media-popup-surface media-tooltip"
    >
      <media-tooltip-label> </media-tooltip-label>
      <media-tooltip-shortcut class="media-tooltip-shortcut"> </media-tooltip-shortcut>
    </media-tooltip>
    <media-fullscreen-button
      class="media-button media-fullscreen-button"
      id="vjs-iSAklLIk-0-8-trigger"
    >
      <media-icon
        name="fullscreen-enter"
        class="media-button-icon media-fullscreen-button-enter-icon"
      > </media-icon>
      <media-icon
        name="fullscreen-exit"
        class="media-button-icon media-fullscreen-button-exit-icon"
      > </media-icon>
    </media-fullscreen-button>
    <media-tooltip
      trigger="vjs-iSAklLIk-0-8-trigger"
      side="top"
      class="media-popup media-popup-safe-area media-popup-transition media-popup-surface media-tooltip"
    >
      <media-tooltip-label> </media-tooltip-label>
      <media-tooltip-shortcut class="media-tooltip-shortcut"> </media-tooltip-shortcut>
    </media-tooltip>
  </media-controls-group>
</template>

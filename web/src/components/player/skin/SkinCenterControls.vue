// Center play / seek cluster (markup copied from the default video skin).
<script setup lang="ts"></script>
<template>
  <media-buffering-indicator class="video-controls-center-buffering">
    <media-controls-group
      class="video-controls-center flex items-center gap-[calc(var(--media-spacing)*6)]"
    >
      <media-seek-button
        class="media-button media-seek-button video-controls-center-button video-controls-center-seek"
        seconds="-10"
      >
        <div class="media-seek-button-content">
          <media-icon
            name="seek"
            class="media-button-icon media-seek-button-backward-icon"
          > </media-icon>
          <span class="media-seek-button-label media-seek-button-backward-label">10</span>
        </div>
      </media-seek-button>
      <media-play-button
        class="media-button media-play-button video-controls-center-button video-controls-center-play"
      >
        <media-icon
          name="restart"
          class="media-button-icon media-play-button-restart-icon video-controls-center-play-icon"
        > </media-icon>
        <media-icon
          name="play"
          class="media-button-icon media-play-button-play-icon video-controls-center-play-icon"
        > </media-icon>
        <media-icon
          name="pause"
          class="media-button-icon media-play-button-pause-icon video-controls-center-play-icon"
        > </media-icon>
      </media-play-button>
      <media-seek-button
        class="media-button media-seek-button video-controls-center-button video-controls-center-seek"
        seconds="10"
      >
        <div class="media-seek-button-content">
          <media-icon name="seek" class="media-button-icon"> </media-icon>
          <span class="media-seek-button-label media-seek-button-forward-label">10</span>
        </div>
      </media-seek-button>
    </media-controls-group>
  </media-buffering-indicator>
</template>

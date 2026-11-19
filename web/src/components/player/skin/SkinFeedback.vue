// Hotkeys, gestures, announcer and status indicators.
<script setup lang="ts"></script>
<template>
  <media-hotkey keys="Space" action="togglePaused"> </media-hotkey>
  <media-hotkey keys="k" action="togglePaused"> </media-hotkey>
  <media-hotkey keys="m" action="toggleMuted"> </media-hotkey>
  <media-hotkey keys="ArrowRight" action="seekStep"> </media-hotkey>
  <media-hotkey keys="ArrowLeft" action="seekStep"> </media-hotkey>
  <media-hotkey keys="l" action="seekStep"> </media-hotkey>
  <media-hotkey keys="j" action="seekStep"> </media-hotkey>
  <media-hotkey keys="ArrowUp" action="volumeStep"> </media-hotkey>
  <media-hotkey keys="ArrowDown" action="volumeStep"> </media-hotkey>
  <media-hotkey keys="0-9" action="seekToPercent"> </media-hotkey>
  <media-hotkey keys="Home" action="seekToPercent" value="0"> </media-hotkey>
  <media-hotkey keys="End" action="seekToPercent" value="100"> </media-hotkey>
  <media-hotkey keys="&gt;" action="speedUp"> </media-hotkey>
  <media-hotkey keys="&lt;" action="speedDown"> </media-hotkey>
  <media-hotkey keys="f" action="toggleFullscreen"> </media-hotkey>
  <media-hotkey keys="c" action="toggleSubtitles"> </media-hotkey>
  <media-hotkey keys="i" action="togglePictureInPicture"> </media-hotkey>
  <media-gesture type="tap" action="togglePaused" pointer="mouse" region="center"> </media-gesture>
  <media-gesture type="tap" action="toggleControls" pointer="touch"> </media-gesture>
  <media-gesture type="doubletap" action="seekStep" region="left"> </media-gesture>
  <media-gesture type="doubletap" action="toggleFullscreen" region="center"> </media-gesture>
  <media-gesture type="doubletap" action="seekStep" region="right"> </media-gesture>
  <media-status-announcer class="media-status-announcer"> </media-status-announcer>
  <div class="video-status-indicators">
    <media-volume-indicator class="media-indicator media-volume-indicator">
      <media-volume-indicator-fill class="media-indicator-content media-volume-indicator-fill">
        <media-icon name="volume-high" class="media-volume-indicator-high-icon"> </media-icon>
        <media-icon name="volume-low" class="media-volume-indicator-low-icon"> </media-icon>
        <media-icon name="volume-off" class="media-volume-indicator-off-icon"> </media-icon>
        <media-volume-indicator-value
          class="media-volume-indicator-value"
        > </media-volume-indicator-value>
      </media-volume-indicator-fill>
    </media-volume-indicator>
    <media-status-indicator
      actions="toggleSubtitles,toggleFullscreen,togglePictureInPicture"
      class="media-indicator media-status-indicator"
    >
      <div class="media-indicator-content media-status-indicator-content">
        <media-icon
          name="captions-on"
          class="media-status-indicator-captions-on-icon"
        > </media-icon>
        <media-icon
          name="captions-off"
          class="media-status-indicator-captions-off-icon"
        > </media-icon>
        <media-icon
          name="fullscreen-enter"
          class="media-status-indicator-fullscreen-enter-icon"
        > </media-icon>
        <media-icon
          name="fullscreen-exit"
          class="media-status-indicator-fullscreen-exit-icon"
        > </media-icon>
        <media-icon name="pip-enter" class="media-status-indicator-pip-enter-icon"> </media-icon>
        <media-icon name="pip-exit" class="media-status-indicator-pip-exit-icon"> </media-icon>
        <media-status-indicator-value
          class="media-status-indicator-value"
        > </media-status-indicator-value>
      </div>
    </media-status-indicator>
    <media-seek-indicator class="media-seek-indicator">
      <media-icon name="chevron" class="media-seek-indicator-icon"> </media-icon>
      <media-seek-indicator-value class="media-seek-indicator-value"> </media-seek-indicator-value>
    </media-seek-indicator>
    <media-status-indicator actions="togglePaused" class="media-playback-status-indicator">
      <media-icon name="play" class="media-playback-status-indicator-play-icon"> </media-icon>
      <media-icon name="pause" class="media-playback-status-indicator-pause-icon"> </media-icon>
    </media-status-indicator>
  </div>
</template>

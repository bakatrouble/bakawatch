// Poster, buffering spinner, error dialog and title.
<script setup lang="ts"></script>
<template>
  <media-poster class="media-poster">
    <img alt="" decoding="async" class="media-poster-image">
  </media-poster>
  <media-buffering-indicator class="media-buffering-indicator">
    <media-icon name="spinner" class="media-buffering-indicator-spinner-icon"> </media-icon>
  </media-buffering-indicator>
  <media-error-dialog class="media-dialog-root">
    <media-dialog-backdrop class="media-dialog-backdrop"> </media-dialog-backdrop>
    <media-dialog-popup class="media-dialog-popup">
      <div class="media-dialog-content">
        <media-dialog-title class="media-dialog-title"> </media-dialog-title>
        <media-dialog-description class="media-dialog-description"> </media-dialog-description>
      </div>
      <div class="media-dialog-actions">
        <media-dialog-close class="media-button media-dialog-close"> </media-dialog-close>
      </div>
    </media-dialog-popup>
  </media-error-dialog>
  <media-title class="media-title"> </media-title>
</template>

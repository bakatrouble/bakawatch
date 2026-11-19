// Bottom bar: backdrop, play/mute/volume, time slider, captions, settings.
<script setup lang="ts">
  import SkinItemTemplate from './SkinItemTemplate'
  import SkinTopControls from './SkinTopControls.vue'

  const CHAPTERS_TEMPLATE = `<div class="media-time-slider-chapter">
<media-slider-track class="media-slider-track media-time-slider-chapter-track">
<media-slider-buffer class="media-slider-buffer media-time-slider-chapter-layer">
</media-slider-buffer>
<media-slider-fill class="media-slider-fill media-time-slider-chapter-layer">
</media-slider-fill>
</media-slider-track>
</div>
`
  const QUALITY_ITEM_TEMPLATE = `<media-menu-radio-item class="media-menu-radio-item">
<span>
<span data-part="label">
</span>
<sup data-part="tier" class="media-menu-tier">
</sup>
</span>
<span data-part="badge" class="media-menu-badge">
</span>
<media-menu-item-indicator force-mount class="media-menu-item-indicator">
<media-icon name="check" class="media-menu-radio-item-icon">
</media-icon>
</media-menu-item-indicator>
</media-menu-radio-item>
`
  const AUDIO_ITEM_TEMPLATE = `<media-menu-radio-item class="media-menu-radio-item">
<span data-part="label">
</span>
<media-menu-item-indicator force-mount class="media-menu-item-indicator">
<media-icon name="check" class="media-menu-radio-item-icon">
</media-icon>
</media-menu-item-indicator>
</media-menu-radio-item>
`
  const RATE_ITEM_TEMPLATE = `<media-menu-radio-item class="media-menu-radio-item">
<span data-part="label">
</span>
<media-menu-item-indicator force-mount class="media-menu-item-indicator">
<media-icon name="check" class="media-menu-radio-item-icon">
</media-icon>
</media-menu-item-indicator>
</media-menu-radio-item>
`
  const CAPTIONS_ITEM_TEMPLATE = `<media-menu-radio-item class="media-menu-radio-item">
<span data-part="label">
</span>
<span data-part="badge" class="media-menu-badge">
</span>
<media-menu-item-indicator force-mount class="media-menu-item-indicator">
<media-icon name="check" class="media-menu-radio-item-icon">
</media-icon>
</media-menu-item-indicator>
</media-menu-radio-item>
`
</script>
<template>
  <media-controls-backdrop class="video-controls-backdrop"> </media-controls-backdrop>
  <media-controls-content class="video-controls video-controls-content">
    <media-tooltip-group>
      <media-controls-group class="video-controls-primary video-controls-compact-primary">
        <media-play-button class="media-button media-play-button" id="vjs-iSAklLIk-0-trigger">
          <media-icon
            name="restart"
            class="media-button-icon media-play-button-restart-icon"
          > </media-icon>
          <media-icon
            name="play"
            class="media-button-icon media-play-button-play-icon"
          > </media-icon>
          <media-icon
            name="pause"
            class="media-button-icon media-play-button-pause-icon"
          > </media-icon>
        </media-play-button>
        <media-tooltip
          trigger="vjs-iSAklLIk-0-trigger"
          side="top"
          class="media-popup media-popup-safe-area media-popup-transition media-popup-surface media-tooltip"
        >
          <media-tooltip-label> </media-tooltip-label>
          <media-tooltip-shortcut class="media-tooltip-shortcut"> </media-tooltip-shortcut>
        </media-tooltip>
        <media-mute-button
          commandfor="vjs-F3QfBzzz-0-popup"
          class="media-button media-mute-button video-controls-volume-button"
          id="vjs-iSAklLIk-0-2-trigger"
        >
          <media-icon
            name="volume-off"
            class="media-button-icon media-mute-button-off-icon"
          > </media-icon>
          <media-icon
            name="volume-low"
            class="media-button-icon media-mute-button-low-icon"
          > </media-icon>
          <media-icon
            name="volume-high"
            class="media-button-icon media-mute-button-high-icon"
          > </media-icon>
        </media-mute-button>
        <media-tooltip
          trigger="vjs-iSAklLIk-0-2-trigger"
          delay="0"
          disabled
          sticky
          side="top"
          class="media-popup media-popup-safe-area media-popup-transition media-popup-surface media-tooltip"
        >
          <media-tooltip-label> </media-tooltip-label>
          <media-tooltip-shortcut class="media-tooltip-shortcut"> </media-tooltip-shortcut>
        </media-tooltip>
        <media-volume-popover
          open-on-hover
          delay="200"
          close-delay="100"
          side="top"
          class="media-popup media-popup-safe-area media-popup-transition media-popup-surface media-volume-popover"
          id="vjs-F3QfBzzz-0-popup"
        >
          <media-volume-slider
            class="media-slider media-volume-slider"
            thumb-alignment="edge"
            orientation="vertical"
          >
            <media-slider-track class="media-slider-track">
              <media-slider-fill class="media-slider-fill"> </media-slider-fill>
            </media-slider-track>
            <media-slider-thumb
              class="media-slider-thumb media-volume-slider-thumb"
            > </media-slider-thumb>
          </media-volume-slider>
        </media-volume-popover>
        <media-controls-group class="video-time-slider-group">
          <media-time
            class="media-time-value video-controls-current-time-value"
            type="current"
          > </media-time>
          <media-time-slider class="media-slider media-time-slider video-controls-time-slider">
            <media-time-slider-chapters class="media-time-slider-chapters">
              <skin-item-template :html="CHAPTERS_TEMPLATE" />
            </media-time-slider-chapters>
            <media-slider-thumb
              class="media-slider-thumb media-time-slider-thumb"
            > </media-slider-thumb>
            <media-slider-preview class="media-slider-preview" overflow="visible">
              <media-slider-thumbnail
                class="media-slider-preview-content media-popup-surface media-slider-thumbnail"
              >
                <img
                  alt=""
                  aria-hidden="true"
                  decoding="async"
                  class="media-slider-thumbnail-image"
                >
                <media-icon
                  name="spinner"
                  class="media-slider-thumbnail-spinner-icon"
                > </media-icon>
              </media-slider-thumbnail>
              <div class="media-slider-preview-content media-time-slider-preview-content">
                <media-time-slider-chapter-title
                  class="media-time-slider-chapter-title"
                > </media-time-slider-chapter-title>
                <media-slider-value
                  class="media-time-slider-value"
                  type="pointer"
                > </media-slider-value>
              </div>
            </media-slider-preview>
          </media-time-slider>
          <media-time
            class="media-time-toggle video-controls-remaining-time-value"
            type="remaining"
            toggle
          > </media-time>
        </media-controls-group>
        <media-captions-button
          class="media-button media-captions-button video-controls-captions-button"
          id="vjs-iSAklLIk-0-3-trigger"
        >
          <media-icon
            name="captions-off"
            class="media-button-icon media-captions-button-off-icon"
          > </media-icon>
          <media-icon
            name="captions-on"
            class="media-button-icon media-captions-button-on-icon"
          > </media-icon>
        </media-captions-button>
        <media-tooltip
          trigger="vjs-iSAklLIk-0-3-trigger"
          side="top"
          class="media-popup media-popup-safe-area media-popup-transition media-popup-surface media-tooltip"
        >
          <media-tooltip-label> </media-tooltip-label>
          <media-tooltip-shortcut class="media-tooltip-shortcut"> </media-tooltip-shortcut>
        </media-tooltip>
        <button
          type="button"
          commandfor="vjs-28BtKs3v-0-popup"
          class="media-button media-settings-menu-trigger video-controls-settings-button"
          id="vjs-iSAklLIk-0-4-trigger"
        >
          <media-icon
            name="gear"
            class="media-button-icon-base media-settings-menu-trigger-icon"
          > </media-icon>
          <media-text class="media-settings-menu-trigger-label" token="menu.settings"
            >Settings</media-text
          >
        </button>
        <media-tooltip
          trigger="vjs-iSAklLIk-0-4-trigger"
          side="top"
          class="media-popup media-popup-safe-area media-popup-transition media-popup-surface media-tooltip"
        >
          <media-text token="menu.settings">Settings</media-text>
        </media-tooltip>
        <media-menu
          side="top"
          align="center"
          class="media-popup media-popup-surface media-menu-popup media-menu-resizable-popup"
          id="vjs-28BtKs3v-0-popup"
        >
          <media-menu-content class="media-menu-content">
            <media-menu-item commandfor="vjs-ZGpCKm5h-0-content" class="media-menu-trigger-item">
              <media-icon name="switches" class="media-menu-trigger-item-icon"> </media-icon>
              <media-text token="menu.quality">Quality</media-text>
              <span class="media-menu-hint">
                <span data-part="value" class="media-menu-hint-label"> </span>
                <media-icon name="chevron" class="media-menu-forward-chevron"> </media-icon>
              </span>
            </media-menu-item>
            <media-menu-content class="media-menu-content" id="vjs-ZGpCKm5h-0-content">
              <media-menu-item class="media-menu-back-item">
                <media-icon name="chevron" class="media-menu-back-chevron"> </media-icon>
                <media-text token="menu.quality">Quality</media-text>
              </media-menu-item>
              <media-menu-separator class="media-menu-separator"> </media-menu-separator>
              <media-quality-radio-group
                class="media-menu-radio-group flex flex-col gap-[calc(var(--media-spacing)*0.5)]"
              >
                <skin-item-template :html="QUALITY_ITEM_TEMPLATE" />
              </media-quality-radio-group>
            </media-menu-content>
            <media-menu-item commandfor="vjs-rPcYSc7i-0-content" class="media-menu-trigger-item">
              <media-icon name="speech" class="media-menu-trigger-item-icon"> </media-icon>
              <media-text token="menu.audio">Audio</media-text>
              <span class="media-menu-hint">
                <span data-part="value" class="media-menu-hint-label"> </span>
                <media-icon name="chevron" class="media-menu-forward-chevron"> </media-icon>
              </span>
            </media-menu-item>
            <media-menu-content class="media-menu-content" id="vjs-rPcYSc7i-0-content">
              <media-menu-item class="media-menu-back-item">
                <media-icon name="chevron" class="media-menu-back-chevron"> </media-icon>
                <media-text token="menu.audio">Audio</media-text>
              </media-menu-item>
              <media-menu-separator class="media-menu-separator"> </media-menu-separator>
              <media-audio-track-radio-group
                class="media-menu-radio-group flex flex-col gap-[calc(var(--media-spacing)*0.5)]"
              >
                <skin-item-template :html="AUDIO_ITEM_TEMPLATE" />
              </media-audio-track-radio-group>
            </media-menu-content>
            <media-menu-item commandfor="vjs-8B_qQK6x-0-content" class="media-menu-trigger-item">
              <media-icon name="speed" class="media-menu-trigger-item-icon"> </media-icon>
              <media-text token="menu.speed">Speed</media-text>
              <span class="media-menu-hint">
                <span data-part="value" class="media-menu-hint-label"> </span>
                <media-icon name="chevron" class="media-menu-forward-chevron"> </media-icon>
              </span>
            </media-menu-item>
            <media-menu-content class="media-menu-content" id="vjs-8B_qQK6x-0-content">
              <media-menu-item class="media-menu-back-item">
                <media-icon name="chevron" class="media-menu-back-chevron"> </media-icon>
                <media-text token="menu.speed">Speed</media-text>
              </media-menu-item>
              <media-menu-separator class="media-menu-separator"> </media-menu-separator>
              <media-playback-rate-radio-group
                class="media-menu-radio-group flex flex-col gap-[calc(var(--media-spacing)*0.5)]"
              >
                <skin-item-template :html="RATE_ITEM_TEMPLATE" />
              </media-playback-rate-radio-group>
            </media-menu-content>
            <media-menu-item commandfor="vjs-fVL6fVBf-0-content" class="media-menu-trigger-item">
              <media-icon name="captions-off" class="media-menu-trigger-item-icon"> </media-icon>
              <media-text token="menu.captions">Captions</media-text>
              <span class="media-menu-hint">
                <span data-part="value" class="media-menu-hint-label"> </span>
                <media-icon name="chevron" class="media-menu-forward-chevron"> </media-icon>
              </span>
            </media-menu-item>
            <media-menu-content class="media-menu-content" id="vjs-fVL6fVBf-0-content">
              <media-menu-item class="media-menu-back-item">
                <media-icon name="chevron" class="media-menu-back-chevron"> </media-icon>
                <media-text token="menu.captions">Captions</media-text>
              </media-menu-item>
              <media-menu-separator class="media-menu-separator"> </media-menu-separator>
              <media-captions-radio-group
                class="media-menu-radio-group flex flex-col gap-[calc(var(--media-spacing)*0.5)]"
              >
                <skin-item-template :html="CAPTIONS_ITEM_TEMPLATE" />
              </media-captions-radio-group>
            </media-menu-content>
          </media-menu-content>
        </media-menu>
      </media-controls-group>
      <skin-top-controls />
    </media-tooltip-group>
  </media-controls-content>
</template>

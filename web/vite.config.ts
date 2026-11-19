import ui from '@nuxt/ui/vite'
import tailwindcss from '@tailwindcss/vite'
import vue from '@vitejs/plugin-vue'
import { defineConfig } from 'vite'

// Video.js v10 registers these custom elements; tell the Vue compiler to
// leave exactly these tags alone (Vue guide: list only the tags used).
const videoJsElements = new Set([
  'media-airplay-button',
  'media-audio-track-radio-group',
  'media-buffering-indicator',
  'media-captions-button',
  'media-captions-radio-group',
  'media-cast-button',
  'media-container',
  'media-controls',
  'media-controls-backdrop',
  'media-controls-content',
  'media-controls-group',
  'media-dialog-backdrop',
  'media-dialog-close',
  'media-dialog-description',
  'media-dialog-popup',
  'media-dialog-title',
  'media-error-dialog',
  'media-fullscreen-button',
  'media-gesture',
  'media-hotkey',
  'media-icon',
  'media-menu',
  'media-menu-content',
  'media-menu-item',
  'media-menu-item-indicator',
  'media-menu-radio-group',
  'media-menu-radio-item',
  'media-menu-separator',
  'media-mute-button',
  'media-pip-button',
  'media-play-button',
  'media-playback-rate-radio-group',
  'media-poster',
  'media-quality-radio-group',
  'media-seek-button',
  'media-seek-indicator',
  'media-seek-indicator-value',
  'media-slider-buffer',
  'media-slider-fill',
  'media-slider-preview',
  'media-slider-thumb',
  'media-slider-thumbnail',
  'media-slider-track',
  'media-slider-value',
  'media-status-announcer',
  'media-status-indicator',
  'media-status-indicator-value',
  'media-text',
  'media-time',
  'media-time-slider',
  'media-time-slider-chapter-title',
  'media-time-slider-chapters',
  'media-title',
  'media-tooltip',
  'media-tooltip-group',
  'media-tooltip-label',
  'media-tooltip-shortcut',
  'media-volume-indicator',
  'media-volume-indicator-fill',
  'media-volume-indicator-value',
  'media-volume-popover',
  'media-volume-slider',
  'hlsjs-video',
  'video-player',
])

export default defineConfig({
  plugins: [
    vue({
      template: {
        compilerOptions: {
          isCustomElement: (tag) => videoJsElements.has(tag),
        },
      },
    }),
    tailwindcss(),
    ui({ ui: { colors: { primary: 'orange' } } }),
  ],
  resolve: {
    alias: {
      '@': new URL('./src', import.meta.url).pathname,
    },
  },
})

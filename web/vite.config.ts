import ui from '@nuxt/ui/vite'
import tailwindcss from '@tailwindcss/vite'
import vue from '@vitejs/plugin-vue'
import { defineConfig } from 'vite'

// Video.js v10 registers these custom elements; tell the Vue compiler to
// leave exactly these tags alone (Vue guide: list only the tags used).
const videoJsElements = new Set(['video-player', 'video-skin', 'hlsjs-video'])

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

import ui from '@nuxt/ui/vite';
import tailwindcss from '@tailwindcss/vite';
import vue from '@vitejs/plugin-vue';
import { defineConfig } from 'vite';

// Video.js v10 registers these custom elements; the Vue skin now only
// needs the player provider plus the HLS and media elements (the store and
// the media source). All UI controls are Vue components.
const videoJsElements = new Set([
    'hlsjs-video',
    'video-player',
    'youtube-media',
    'media-container',
]);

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
});

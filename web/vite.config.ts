import { Server } from 'node:http';
import ui from '@nuxt/ui/vite';
import tailwindcss from '@tailwindcss/vite';
import vue from '@vitejs/plugin-vue';
import { defineConfig, type Plugin } from 'vite';
import { gitRevision } from './git-revision';

// Video.js v10 registers these custom elements; the Vue skin now only
// needs the player provider plus the HLS and media elements (the store and
// the media source). All UI controls are Vue components.
const videoJsElements = new Set([
    'hlsjs-video',
    'video-player',
    'youtube-media',
    'media-container',
]);

// The debug server reverse-proxies this dev server with a client that keeps
// an idle socket for 60 s. Node closes an idle keep-alive socket after 5 s
// by default, so a request that reuses a pooled socket can meet a closed one
// and be answered 502. Node's idle timeout is set above the proxy's pool.
const PROXY_POOL_IDLE_MS = 60_000;
const keepAliveForProxy: Plugin = {
    name: 'keep-alive-for-debug-proxy',
    configureServer(server) {
        if (server.httpServer instanceof Server) {
            server.httpServer.keepAliveTimeout = PROXY_POOL_IDLE_MS + 5_000;
            server.httpServer.headersTimeout = PROXY_POOL_IDLE_MS + 6_000;
        }
    },
};

export default defineConfig({
    define: {
        __APP_GIT_SHA__: JSON.stringify(gitRevision()),
    },
    plugins: [
        keepAliveForProxy,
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

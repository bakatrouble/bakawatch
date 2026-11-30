import { Server } from 'node:http';

import tailwindcss from '@tailwindcss/vite';
import vize from '@vizejs/vite-plugin';
import { type Plugin, defineConfig } from 'vite-plus';

import { gitRevision } from './git-revision.ts';
import fmtConfig from './oxfmt.config.ts';
import lintConfig from './oxlint.config.ts';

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
    configureServer(server) {
        if (server.httpServer instanceof Server) {
            server.httpServer.keepAliveTimeout = PROXY_POOL_IDLE_MS + 5000;
            server.httpServer.headersTimeout = PROXY_POOL_IDLE_MS + 6000;
        }
    },
    name: 'keep-alive-for-debug-proxy',
};

const testConfig = {
    environment: 'node',
    include: ['packages/*/tests/**/*.test.ts'],
};

export default defineConfig(({ command }) => {
    const keepTestIds = command !== 'build' || process.env.KEEP_TEST_IDS === '1';
    return {
        define: {
            __APP_GIT_SHA__: JSON.stringify(gitRevision()),
            __TEST_IDS__: JSON.stringify(keepTestIds),
        },
        fmt: fmtConfig,
        lint: lintConfig,
        plugins: [
            keepAliveForProxy,
            vize({
                customElements: [...videoJsElements],
            }),
            tailwindcss(),
        ],
        resolve: {
            alias: {
                '@': new URL('./packages/app/src', import.meta.url).pathname,
            },
        },
        test: testConfig,
    };
});

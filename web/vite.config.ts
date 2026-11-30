import { Server } from 'node:http';
import tailwindcss from '@tailwindcss/vite';
import vue from '@vitejs/plugin-vue';
import { defineConfig, type Plugin } from 'vite';
import { gitRevision } from './git-revision.ts';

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

// Node type numbers of the Vue template compiler (NodeTypes): ELEMENT, ATTRIBUTE,
// DIRECTIVE and SIMPLE_EXPRESSION. Named here so the transform needs no compiler import.
const ELEMENT = 1;
const ATTRIBUTE = 6;
const DIRECTIVE = 7;
const SIMPLE_EXPRESSION = 4;

type VueOptions = NonNullable<Parameters<typeof vue>[0]>;
type NodeTransform = NonNullable<
    NonNullable<VueOptions['template']>['compilerOptions']
>['nodeTransforms'] extends (infer T)[] | undefined
    ? T
    : never;

// Release builds drop data-testid (static and bound) from every template, so the
// test hooks do not ship. The dev server and tests keep them; KEEP_TEST_IDS=1
// keeps them in a build.
const stripTestIds: NodeTransform = (node) => {
    if (node.type !== ELEMENT) {
        return;
    }
    node.props = node.props.filter(
        (prop) =>
            !(prop.type === ATTRIBUTE && prop.name === 'data-testid') &&
            !(
                prop.type === DIRECTIVE &&
                prop.name === 'bind' &&
                prop.arg?.type === SIMPLE_EXPRESSION &&
                prop.arg.content === 'data-testid'
            ),
    );
};

export default defineConfig(({ command }) => {
    const keepTestIds = command !== 'build' || process.env.KEEP_TEST_IDS === '1';
    return {
        define: {
            __APP_GIT_SHA__: JSON.stringify(gitRevision()),
            __TEST_IDS__: JSON.stringify(keepTestIds),
        },
        plugins: [
            keepAliveForProxy,
            vue({
                template: {
                    compilerOptions: {
                        isCustomElement: (tag) => videoJsElements.has(tag),
                        nodeTransforms: keepTestIds ? [] : [stripTestIds],
                    },
                },
            }),
            tailwindcss(),
        ],
        resolve: {
            alias: {
                '@': new URL('./packages/app/src', import.meta.url).pathname,
            },
        },
    };
});

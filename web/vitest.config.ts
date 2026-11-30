import { defineConfig } from 'vitest/config';
import { gitRevision } from './git-revision';

export default defineConfig({
    define: {
        __APP_GIT_SHA__: JSON.stringify(gitRevision()),
        __TEST_IDS__: JSON.stringify(true),
    },
    test: {
        environment: 'node',
        include: ['app/**/*.test.ts'],
    },
    resolve: {
        alias: {
            '@': new URL('./app', import.meta.url).pathname,
        },
    },
});

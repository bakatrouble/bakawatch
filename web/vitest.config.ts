import { defineConfig } from 'vitest/config';
import { gitRevision } from './git-revision';

export default defineConfig({
    define: {
        __APP_GIT_SHA__: JSON.stringify(gitRevision()),
        __TEST_IDS__: JSON.stringify(true),
    },
    test: {
        environment: 'node',
        include: ['packages/*/tests/**/*.test.ts'],
    },
    resolve: {
        alias: {
            '@': new URL('./packages/app/src', import.meta.url).pathname,
        },
    },
});

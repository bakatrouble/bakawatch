import { defineConfig } from 'vitest/config';
import { gitRevision } from './git-revision';

export default defineConfig({
    define: {
        __APP_GIT_SHA__: JSON.stringify(gitRevision()),
    },
    test: {
        environment: 'node',
        include: ['src/**/*.test.ts'],
    },
    resolve: {
        alias: {
            '@': new URL('./src', import.meta.url).pathname,
        },
    },
});

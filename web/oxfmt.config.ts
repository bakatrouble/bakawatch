import type { UserConfig } from 'vite-plus';

// Format config for vp fmt (imported by vite.config.ts as the fmt block).
const fmtConfig: NonNullable<UserConfig['fmt']> = {
    printWidth: 100,
    tabWidth: 4,
    useTabs: false,
    semi: true,
    singleQuote: true,
    trailingComma: 'all',
    // Biome organizeImports: sort import declarations.
    sortImports: {},
    ignorePatterns: [
        // bun writes package.json; vp fmt would reorder its fields and dependencies.
        '**/package.json',
        'dist',
        'node_modules',
        'packages/api/src/ws-types',
        'packages/api/src/generated',
        'packages/api/src/realtime/generated',
        'auto-imports.d.ts',
        'components.d.ts',
    ],
};

export default fmtConfig;

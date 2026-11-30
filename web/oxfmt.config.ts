import { defineConfig } from 'oxfmt';

// Formatter for the web app (oxfmt). Mirrors the Biome settings it replaces.
export default defineConfig({
    printWidth: 100,
    tabWidth: 4,
    useTabs: false,
    semi: true,
    singleQuote: true,
    trailingComma: 'all',
    // package.json keeps its field order.
    sortPackageJson: false,
});

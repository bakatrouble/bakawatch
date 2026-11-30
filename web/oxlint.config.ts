import { defineConfig } from 'oxlint';
import { configs } from 'oxlint-plugin-vize';

// Lint rules for the web app. Run by `bun run check`: `oxlint .` covers scripts,
// .vue script blocks and the Vue template rules (oxlint-plugin-vize), and
// `oxlint-tailwindcss-vue` covers the Tailwind classes in .vue templates.
export default defineConfig({
    plugins: ['vue', 'typescript', 'oxc', 'unicorn'],
    jsPlugins: ['oxlint-tailwindcss', 'oxlint-plugin-vize', './tools/oxlint/e2e-rules.mjs'],
    ignorePatterns: [
        'dist/**',
        'node_modules/**',
        'packages/api/src/generated/**',
        'packages/api/src/realtime/generated/**',
        'auto-imports.d.ts',
        'components.d.ts',
    ],
    // Correctness and suspicious rules run as warnings (the rules Biome's recommended
    // preset enforced). The rules listed below add the Vue and Tailwind checks.
    categories: {
        correctness: 'warn',
        suspicious: 'warn',
        pedantic: 'off',
        perf: 'off',
        style: 'off',
        restriction: 'off',
        nursery: 'off',
    },
    settings: {
        tailwindcss: {
            // Resolved relative to this file: the CSS that imports Tailwind and defines the theme.
            entryPoint: 'packages/ui/src/style.css',
        },
    },
    rules: {
        // Vue essential rules: oxlint-plugin-vize's essential pack, plus the script rules
        // oxlint's built-in vue plugin provides (eslint-plugin-vue flat/essential).
        ...configs.essential,
        'vue/no-arrow-functions-in-watch': 'error',
        'vue/no-async-in-computed-properties': 'error',
        'vue/no-computed-properties-in-data': 'error',
        'vue/no-deprecated-data-object-declaration': 'error',
        'vue/no-deprecated-delete-set': 'error',
        'vue/no-deprecated-destroyed-lifecycle': 'error',
        'vue/no-deprecated-events-api': 'error',
        'vue/no-deprecated-model-definition': 'error',
        'vue/no-deprecated-props-default-this': 'error',
        'vue/no-deprecated-vue-config-keycodes': 'error',
        'vue/no-dupe-keys': 'error',
        'vue/no-export-in-script-setup': 'error',
        'vue/no-expose-after-await': 'error',
        'vue/no-lifecycle-after-await': 'error',
        'vue/no-reserved-component-names': 'error',
        'vue/no-reserved-keys': 'error',
        'vue/no-reserved-props': 'error',
        'vue/no-shared-component-data': 'error',
        'vue/no-side-effects-in-computed-properties': 'error',
        'vue/no-watch-after-await': 'error',
        'vue/prefer-import-from-vue': 'error',
        'vue/require-prop-type-constructor': 'error',
        'vue/require-render-return': 'error',
        'vue/require-slots-as-functions': 'error',
        'vue/return-in-computed-property': 'error',
        'vue/return-in-emits-validator': 'error',
        'vue/valid-define-emits': 'error',
        'vue/valid-define-options': 'error',
        'vue/valid-define-props': 'error',
        'vue/valid-next-tick': 'error',
        // Kebab-case attributes and v-on event names on custom components.
        'vize/vue/attribute-hyphenation': ['error', 'always'],
        'vize/vue/v-on-event-hyphenation': ['error', 'always'],
        // Kebab-case component names in templates.
        'vize/vue/component-name-in-template-casing': [
            'error',
            'kebab-case',
            { registeredComponentsOnly: false },
        ],
        // Script first, then template, then style.
        'vize/vue/sfc-element-order': [
            'error',
            { order: [['script', 'script[setup]'], 'template', 'style'] },
        ],
        // Replaces Biome useVueNextTickPromise: nextTick is awaited, not given a callback.
        'vue/next-tick-style': 'warn',
        // Replaces Biome useScopedStyles: <style> blocks carry the scoped attribute.
        'vize/vue/enforce-style-attribute': ['warn', { allow: ['scoped'] }],
        // Replaces Biome noStaticElementInteractions: click handlers need a role or a native element.
        'vize/a11y/no-static-element-interactions': 'warn',
        // Warning for now: the shadcn-vue components in packages/ui are single-word.
        'vize/vue/multi-word-component-names': 'warn',
        // Report-only for now, as the ESLint Tailwind rules were.
        'tailwindcss/enforce-sort-order': 'warn',
        'tailwindcss/enforce-shorthand': 'warn',
        'tailwindcss/enforce-canonical': 'warn',
        'tailwindcss/no-unnecessary-arbitrary-value': 'warn',
        'tailwindcss/no-deprecated-classes': 'warn',
        'tailwindcss/no-duplicate-classes': 'warn',
        'tailwindcss/no-conflicting-classes': 'warn',
        // Scoped and feature hook classes (room-*, skin-*, ...) are project names, not Tailwind
        // utilities, so they are not reported. Keep these prefixes free of real utility names.
        'tailwindcss/no-unknown-classes': [
            'warn',
            {
                ignorePrefixes: ['room-', 'skin-', 'app-', 'playlist-', 'video-', 'toaster'],
            },
        ],
    },
    overrides: [
        {
            // Route components are single-word by design (Landing, Room, ...).
            files: ['packages/*/src/pages/**/*.vue'],
            rules: {
                'vize/vue/multi-word-component-names': 'off',
            },
        },
        {
            // E2E tests check behaviour: what the viewer can do and what happens after
            // an action. These rules stop the content checks (computed styles, pixel
            // metrics, screenshots, accessible names and exact copy) from being written.
            files: ['e2e/**/*.ts'],
            rules: {
                'no-restricted-properties': [
                    'error',
                    ...[
                        'toHaveCSS',
                        'toHaveAccessibleName',
                        'toHaveAccessibleDescription',
                        'toHaveScreenshot',
                        'getComputedStyle',
                        'getBoundingClientRect',
                        'elementFromPoint',
                        'scrollWidth',
                        'scrollHeight',
                        'clientWidth',
                        'clientHeight',
                        'offsetWidth',
                        'offsetHeight',
                    ].map((property) => ({
                        property,
                        message:
                            'E2E tests check behaviour, not layout or styling. Assert the state the viewer can act on or sees.',
                    })),
                ],
                'e2e/no-content-assertions': 'error',
            },
        },
    ],
});

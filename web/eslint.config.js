// ESLint runs only the Vue-specific rules that Biome does not cover:
// template casing and SFC block order. Script and style linting, and all
// formatting, belong to Biome (biome.json).
import eslintPluginTailwindcss from 'eslint-plugin-tailwindcss';
import pluginVue from 'eslint-plugin-vue';
import tseslint from 'typescript-eslint';
import vueParser from 'vue-eslint-parser';

export default [
    {
        ignores: [
            'dist/**',
            'node_modules/**',
            'app/api/generated/**',
            'app/realtime/generated/**',
            // Vendored shadcn-vue primitives (uipkge registry); kept as installed.
            'app/components/ui/**',
            'auto-imports.d.ts',
            'components.d.ts',
        ],
    },
    // "essential" only: the stylistic Vue presets fight Biome's formatter.
    ...pluginVue.configs['flat/essential'],
    // Tailwind class checks (class order, canonical names, arbitrary values) for
    // templates and scripts; the theme comes from the Tailwind CSS entry.
    eslintPluginTailwindcss.configs.recommended,
    {
        // The preset must not replace the parser: TypeScript files keep the TS parser.
        languageOptions: {
            parser: vueParser,
            parserOptions: {
                parser: tseslint.parser,
                extraFileExtensions: ['.vue'],
                sourceType: 'module',
            },
        },
        settings: {
            tailwindcss: {
                cssConfigPath: './app/style.css',
            },
        },
        // Warnings for now: the first run is a report, not a gate.
        rules: {
            'tailwindcss/classnames-order': 'warn',
            'tailwindcss/enforces-shorthand': 'warn',
            'tailwindcss/enforces-canonical-classname': 'warn',
            // Scoped classes live in <style scoped> blocks and sibling .css
            // modules the rule cannot read through cssConfigPath; naming them
            // is the project's pattern, so the rule is off (the preset turns
            // it on).
            'tailwindcss/no-custom-classname': 'off',
            'tailwindcss/no-unnecessary-arbitrary-value': 'warn',
        },
    },
    {
        files: ['**/*.vue'],
        languageOptions: {
            parser: vueParser,
            parserOptions: {
                parser: tseslint.parser,
                extraFileExtensions: ['.vue'],
                sourceType: 'module',
            },
        },
        rules: {
            // Script first, then template, then style.
            'vue/block-order': [
                'error',
                { order: [['script', 'script[setup]'], 'template', 'style'] },
            ],
            // Kebab-case in templates.
            'vue/attribute-hyphenation': ['error', 'always'],
            'vue/v-on-event-hyphenation': ['error', 'always'],
            'vue/component-name-in-template-casing': [
                'error',
                'kebab-case',
                { registeredComponentsOnly: false },
            ],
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
            'no-restricted-syntax': [
                'error',
                {
                    selector:
                        "CallExpression[callee.property.name=/^(toHaveText|toContainText)$/][arguments.0.type='Literal'][arguments.0.value!='']",
                    message:
                        'Exact copy is content. Assert the state, or the server-defined value; if the text is server-defined, disable this rule on that line with the reason.',
                },
                {
                    selector:
                        'CallExpression[callee.property.name=/^(toHaveText|toContainText)$/][arguments.0.regex]',
                    message:
                        'Text matching is content. Assert the state, or the server-defined value; use a data-testid for the element.',
                },
                {
                    selector:
                        'CallExpression[callee.property.name=/^(getByText|getByLabel|getByPlaceholder|getByTitle|getByAltText)$/]',
                    message:
                        'Copy, labels and titles are content. Give the element a data-testid in the app and locate it with getByTestId.',
                },
                {
                    selector:
                        "CallExpression[callee.property.name='getByRole'] > ObjectExpression > Property[key.name='name']",
                    message:
                        'Accessible names are content. Give the element a data-testid in the app and locate it with getByTestId.',
                },
                {
                    selector:
                        "CallExpression[callee.property.name='locator'][arguments.0.value=/text=|has-text|:text/]",
                    message: 'Text selectors are content. Give the element a data-testid.',
                },
            ],
        },
    },
    {
        files: ['app/pages/**/*.vue'],
        rules: {
            // Route components are single-word by design (Landing, Room, ...).
            'vue/multi-word-component-names': 'off',
        },
    },
];

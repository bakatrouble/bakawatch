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
            'src/api/generated/**',
            'src/realtime/generated/**',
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
                cssConfigPath: './src/style.css',
            },
        },
        // Warnings for now: the first run is a report, not a gate.
        rules: {
            'tailwindcss/classnames-order': 'warn',
            'tailwindcss/enforces-shorthand': 'warn',
            'tailwindcss/enforces-canonical-classname': 'warn',
            'tailwindcss/no-custom-classname': 'warn',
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
        files: ['src/pages/**/*.vue'],
        rules: {
            // Route components are single-word by design (Landing, Room, ...).
            'vue/multi-word-component-names': 'off',
        },
    },
];

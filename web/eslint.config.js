// ESLint runs only the Vue-specific rules that Biome does not cover:
// template casing and SFC block order. Script and style linting, and all
// formatting, belong to Biome (biome.json).
import pluginVue from 'eslint-plugin-vue'
import tseslint from 'typescript-eslint'
import vueParser from 'vue-eslint-parser'

export default [
  {
    ignores: ['dist/**', 'node_modules/**', 'src/api/generated/**', 'src/realtime/generated/**'],
  },
  // "essential" only: the stylistic Vue presets fight Biome's formatter.
  ...pluginVue.configs['flat/essential'],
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
      'vue/block-order': ['error', { order: [['script', 'script[setup]'], 'template', 'style'] }],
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
    files: ['src/components/ui/**/*.vue'],
    rules: {
      // Generated shadcn-vue registry code uses PascalCase. Kebab-case is
      // impossible here: Button, Input, Table and Dialog collide with native
      // elements (<button>, <input>, <table>, <dialog>).
      'vue/component-name-in-template-casing': 'off',
      // shadcn-vue components are single-word by design.
      'vue/multi-word-component-names': 'off',
    },
  },
  {
    files: ['src/pages/**/*.vue'],
    rules: {
      // Route components are single-word by design (Landing, Room, ...).
      'vue/multi-word-component-names': 'off',
    },
  },
]

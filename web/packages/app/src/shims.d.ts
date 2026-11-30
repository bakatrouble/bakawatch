/** Git revision of this build, defined by the Vite and Vitest configs. */
declare const __APP_GIT_SHA__: string;

/** False in release builds: data-testid hooks are stripped from templates and render functions. */
declare const __TEST_IDS__: boolean;

declare module '*.vue' {
    import type { DefineComponent } from 'vue';

    const component: DefineComponent<object, object, unknown>;
    export default component;
}

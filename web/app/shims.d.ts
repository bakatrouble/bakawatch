/** Git revision of this build, defined by the Vite and Vitest configs. */
declare const __APP_GIT_SHA__: string;

declare module '*.vue' {
    import type { DefineComponent } from 'vue';

    const component: DefineComponent<object, object, unknown>;
    export default component;
}

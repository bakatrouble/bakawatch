import { PiniaColada } from '@pinia/colada';
import { createPinia } from 'pinia';
import { createApp } from 'vue';
import App from './App.vue';
import { router } from './router';
import './style.css';
import ui from '@nuxt/ui/vue-plugin';
import { isTelemetryEnabled } from './telemetry/gate';

// The OpenTelemetry SDK is a separate chunk, fetched only when telemetry is
// enabled and never before the first render. Events raised before it loads
// are dropped, the same as before the SDK started.
if (isTelemetryEnabled()) {
    void import('./telemetry/browser').then(({ initBrowserTelemetry }) => initBrowserTelemetry());
}

const app = createApp(App);

const pinia = createPinia();

app.use(pinia);
// Defaults: 5s staleTime, refetch on mount/focus/reconnect. No custom
// plugins needed; the app has no SSR and wants fresh session data.
app.use(PiniaColada);
app.use(router);
app.use(ui);

app.mount('#app');

import { PiniaColada } from '@pinia/colada';
import { createPinia } from 'pinia';
import { createApp } from 'vue';
import App from './App.vue';
import { router } from './router';
import './style.css';
import ui from '@nuxt/ui/vue-plugin';
import { initBrowserTelemetry } from './telemetry/browser';

initBrowserTelemetry();

const app = createApp(App);

const pinia = createPinia();

app.use(pinia);
// Defaults: 5s staleTime, refetch on mount/focus/reconnect. No custom
// plugins needed; the app has no SSR and wants fresh session data.
app.use(PiniaColada);
app.use(router);
app.use(ui);

app.mount('#app');

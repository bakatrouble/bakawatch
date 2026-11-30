import { useAccountDialogStore } from '@bakawatch/common/stores/account-dialog.ts';
import { useAuthModalStore } from '@bakawatch/common/stores/auth-modal.ts';
import { useSession } from '@bakawatch/core/composables/useSession.ts';
import { logRouteNavigation } from '@bakawatch/shared/telemetry/events.ts';
import { type RouteRecordRaw, createRouter, createWebHistory } from 'vue-router';

import { authorizeRoute } from './auth-guard';

export const routes: RouteRecordRaw[] = [
    { component: () => import('../pages/Landing.vue'), name: 'landing', path: '/' },
    { component: () => import('@bakawatch/room/pages/Room.vue'), name: 'room', path: '/room/:id' },
    {
        component: () => import('@bakawatch/room/pages/Embed.vue'),
        name: 'embed',
        path: '/room/:id/embed',
    },
    {
        component: () => import('@bakawatch/room/pages/Player.vue'),
        name: 'player',
        path: '/room/:id/player',
    },
    {
        component: () => import('@bakawatch/room/pages/Control.vue'),
        name: 'control',
        path: '/room/:id/control',
    },
    {
        beforeEnter: (to, from) => {
            useAccountDialogStore().show();
            const back = from.fullPath;
            if (from.name === undefined || back === to.path) {
                return { path: '/' };
            }
            return { path: back };
        },
        // Entry point only: nothing renders here. The guard opens the
        // account dialog and replaces the route with the page the user came
        // from (or '/'), so the URL never sticks on /account. The route is
        // kept for bookmarks and the OIDC link flow; the server link
        // callback itself answers JSON and never redirects anywhere.
        component: { render: () => undefined },
        meta: { requiresAuth: true },
        name: 'account',
        path: '/account',
    },
    {
        component: () => import('../pages/Admin.vue'),
        meta: { requiresAdmin: true, requiresAuth: true },
        name: 'admin',
        path: '/admin',
    },
    { path: '/docs', redirect: '/docs/scalar/rest' },
    { path: '/docs/scalar', redirect: '/docs/scalar/rest' },
    {
        component: () => import('../pages/DocsScalarRest.vue'),
        name: 'docs-scalar-rest',
        path: '/docs/scalar/rest',
    },
    {
        component: () => import('../pages/DocsScalarWs.vue'),
        name: 'docs-scalar-ws',
        path: '/docs/scalar/ws',
    },
    { path: '/docs/redoc', redirect: '/docs/redoc/rest' },
    {
        component: () => import('../pages/DocsRedocRest.vue'),
        name: 'docs-redoc-rest',
        path: '/docs/redoc/rest',
    },
    {
        component: () => import('../pages/DocsRedocWs.vue'),
        name: 'docs-redoc-ws',
        path: '/docs/redoc/ws',
    },
    // Former URLs redirect to their replacements.
    { path: '/docs/rest', redirect: '/docs/scalar/rest' },
    { path: '/docs/ws', redirect: '/docs/scalar/ws' },
    { path: '/docs2', redirect: '/docs/redoc/rest' },
    { path: '/docs2/rest', redirect: '/docs/redoc/rest' },
    { path: '/docs2/ws', redirect: '/docs/redoc/ws' },
];

export const router = createRouter({
    history: createWebHistory(),
    routes,
});

router.beforeEach((to) => {
    navigationStartedAt = Date.now();
    return authorizeRoute(to, useSession(), (target) => {
        useAuthModalStore().openLogin(target);
    });
});

// Route name plus duration and the raw room slug; the path is never logged
// raw (room ids ship as room.id instead).
let navigationStartedAt = 0;

router.afterEach((to) => {
    const name = typeof to.name === 'string' ? to.name : 'unknown';
    const rawId = to.params.id;
    const id = Array.isArray(rawId) ? rawId[0] : rawId;
    logRouteNavigation(
        name,
        Date.now() - navigationStartedAt,
        typeof id === 'string' ? id : undefined,
    );
});

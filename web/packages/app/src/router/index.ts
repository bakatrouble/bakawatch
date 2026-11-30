import { useAccountDialogStore } from '@bakawatch/common/stores/account-dialog.ts';
import { useAuthModalStore } from '@bakawatch/common/stores/auth-modal.ts';
import { useSession } from '@bakawatch/core/composables/useSession.ts';
import { logRouteNavigation } from '@bakawatch/shared/telemetry/events.ts';
import { createRouter, createWebHistory, type RouteRecordRaw } from 'vue-router';
import { authorizeRoute } from './auth-guard';

export const routes: RouteRecordRaw[] = [
    { path: '/', name: 'landing', component: () => import('../pages/Landing.vue') },
    { path: '/room/:id', name: 'room', component: () => import('@bakawatch/room/pages/Room.vue') },
    {
        path: '/room/:id/embed',
        name: 'embed',
        component: () => import('@bakawatch/room/pages/Embed.vue'),
    },
    {
        path: '/room/:id/player',
        name: 'player',
        component: () => import('@bakawatch/room/pages/Player.vue'),
    },
    {
        path: '/room/:id/control',
        name: 'control',
        component: () => import('@bakawatch/room/pages/Control.vue'),
    },
    {
        path: '/account',
        name: 'account',
        meta: { requiresAuth: true },
        // Entry point only: nothing renders here. The guard opens the
        // account dialog and replaces the route with the page the user came
        // from (or '/'), so the URL never sticks on /account. The route is
        // kept for bookmarks and the OIDC link flow; the server link
        // callback itself answers JSON and never redirects anywhere.
        component: { render: () => null },
        beforeEnter: (to, from) => {
            useAccountDialogStore().show();
            const back = from.fullPath;
            if (from.name === undefined || back === to.path) {
                return { path: '/' };
            }
            return { path: back };
        },
    },
    {
        path: '/admin',
        name: 'admin',
        component: () => import('../pages/Admin.vue'),
        meta: { requiresAuth: true, requiresAdmin: true },
    },
    { path: '/docs', redirect: '/docs/scalar/rest' },
    { path: '/docs/scalar', redirect: '/docs/scalar/rest' },
    {
        path: '/docs/scalar/rest',
        name: 'docs-scalar-rest',
        component: () => import('../pages/DocsScalarRest.vue'),
    },
    {
        path: '/docs/scalar/ws',
        name: 'docs-scalar-ws',
        component: () => import('../pages/DocsScalarWs.vue'),
    },
    { path: '/docs/redoc', redirect: '/docs/redoc/rest' },
    {
        path: '/docs/redoc/rest',
        name: 'docs-redoc-rest',
        component: () => import('../pages/DocsRedocRest.vue'),
    },
    {
        path: '/docs/redoc/ws',
        name: 'docs-redoc-ws',
        component: () => import('../pages/DocsRedocWs.vue'),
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

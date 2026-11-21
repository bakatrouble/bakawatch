import { createRouter, createWebHistory, type RouteRecordRaw } from 'vue-router';
import { useSession } from '../composables/useSession';
import { useAccountDialogStore } from '../stores/account-dialog';
import { logRouteNavigation } from '../telemetry/events';

export const routes: RouteRecordRaw[] = [
    { path: '/', name: 'landing', component: () => import('../pages/Landing.vue') },
    { path: '/room/:id', name: 'room', component: () => import('../pages/Room.vue') },
    { path: '/room/:id/embed', name: 'embed', component: () => import('../pages/Embed.vue') },
    { path: '/room/:id/player', name: 'player', component: () => import('../pages/Player.vue') },
    {
        path: '/room/:id/control',
        name: 'control',
        component: () => import('../pages/Control.vue'),
    },
    { path: '/login', name: 'login', component: () => import('../pages/Login.vue') },
    { path: '/register', name: 'register', component: () => import('../pages/Register.vue') },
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
            if (
                from.name === undefined ||
                back === to.path ||
                back.startsWith('/login') ||
                back.startsWith('/register')
            ) {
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
    { path: '/privacy', name: 'privacy', component: () => import('../pages/Privacy.vue') },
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
    // Former URLs, kept so existing links keep working.
    { path: '/docs/rest', redirect: '/docs/scalar/rest' },
    { path: '/docs/ws', redirect: '/docs/scalar/ws' },
    { path: '/docs2', redirect: '/docs/redoc/rest' },
    { path: '/docs2/rest', redirect: '/docs/redoc/rest' },
    { path: '/docs2/ws', redirect: '/docs/redoc/ws' },
    { path: '/terms', name: 'terms', component: () => import('../pages/Terms.vue') },
    { path: '/imprint', name: 'imprint', component: () => import('../pages/Imprint.vue') },
];

export const router = createRouter({
    history: createWebHistory(),
    routes,
});

router.beforeEach(async (to) => {
    navigationStartedAt = Date.now();
    if (!to.meta.requiresAuth) {
        return true;
    }
    const { session, fetchMe } = useSession();
    if (session.value.status !== 'logged-in') {
        await fetchMe();
    }
    if (session.value.status !== 'logged-in') {
        return { path: '/login', query: { redirect: to.fullPath } };
    }
    if (to.meta.requiresAdmin && session.value.role !== 'admin') {
        return { path: '/login', query: { redirect: to.fullPath } };
    }
    return true;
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

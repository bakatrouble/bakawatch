import { createRouter, createWebHistory, type RouteRecordRaw } from 'vue-router'
import { useSession } from '../composables/useSession'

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
    component: () => import('../pages/Account.vue'),
    meta: { requiresAuth: true },
  },
  {
    path: '/admin',
    name: 'admin',
    component: () => import('../pages/Admin.vue'),
    meta: { requiresAuth: true, requiresAdmin: true },
  },
  { path: '/privacy', name: 'privacy', component: () => import('../pages/Privacy.vue') },
  { path: '/terms', name: 'terms', component: () => import('../pages/Terms.vue') },
  { path: '/imprint', name: 'imprint', component: () => import('../pages/Imprint.vue') },
]

export const router = createRouter({
  history: createWebHistory(),
  routes,
})

router.beforeEach(async (to) => {
  if (!to.meta.requiresAuth) {
    return true
  }
  const { session, fetchMe } = useSession()
  if (session.value.status !== 'logged-in') {
    await fetchMe()
  }
  if (session.value.status !== 'logged-in') {
    return { path: '/login', query: { redirect: to.fullPath } }
  }
  if (to.meta.requiresAdmin && session.value.role !== 'admin') {
    return { path: '/login', query: { redirect: to.fullPath } }
  }
  return true
})

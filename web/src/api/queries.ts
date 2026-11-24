// Shared Pinia Colada query keys and read (GET) query definitions. The
// key factory is the single source of truth: mutations invalidate through
// it, and the session/my-rooms stores seed it via setQueryData.
import { defineQuery } from '@pinia/colada';
import { getMe, getPasswordPolicy, listAllRooms, listMyRooms, listUsers } from './http';

// ['me'] covers the session; ['me', 'rooms'] nests under it so one prefix
// invalidation refreshes both after login/logout/register.
export const queryKeys = {
    me: ['me'],
    myRooms: ['me', 'rooms'],
    adminUsers: ['admin', 'users'],
    adminRooms: ['admin', 'rooms'],
    authPolicy: ['auth', 'policy'],
} as const;

// GET /api/me (session). Consumed indirectly: the session store fetches via
// the wrapper and seeds this entry, so guards and pages keep calling it.
export const useMeQuery = defineQuery({
    key: queryKeys.me,
    query: () => getMe(),
});

// GET /api/auth/policy: the server's password minimum (public, no session).
export const useAuthPolicyQuery = defineQuery({
    key: queryKeys.authPolicy,
    query: () => getPasswordPolicy(),
});

// GET /api/me/rooms (rooms owned by the logged-in account).
export const useMyRoomsQuery = defineQuery({
    key: queryKeys.myRooms,
    query: () => listMyRooms(),
});

// GET /api/admin/users (site admins only).
export const useAdminUsersQuery = defineQuery({
    key: queryKeys.adminUsers,
    query: () => listUsers(),
});

// GET /api/admin/rooms, paged until total (site admins only).
export const useAdminRoomsQuery = defineQuery({
    key: queryKeys.adminRooms,
    query: () => listAllRooms(),
});

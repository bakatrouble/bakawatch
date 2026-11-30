// Shared Pinia Colada query keys and read (GET) query definitions. The
// key factory is the single source of truth: mutations invalidate through
// it, and the session/my-rooms stores seed it via setQueryData.
import { defineQuery } from '@pinia/colada';

import { getPasswordPolicy, listAllRooms, listUsers } from './http';

// ['me'] covers the session; ['me', 'rooms'] nests under it so one prefix
// invalidation refreshes both after login/logout/register.
export const queryKeys = {
    adminRooms: ['admin', 'rooms'],
    adminUsers: ['admin', 'users'],
    authPolicy: ['auth', 'policy'],
    me: ['me'],
    myRooms: ['me', 'rooms'],
} as const;

// GET /api/auth/policy: the server's password minimum (public, no session).
export const useAuthPolicyQuery = defineQuery({
    key: queryKeys.authPolicy,
    query: () => getPasswordPolicy(),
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

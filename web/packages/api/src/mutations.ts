// Pinia Colada write (non-GET) mutation definitions. Wrappers from
// ./http stay the mutation functions, unchanged; each mutation invalidates
// the query keys it affects (see ./queries).
import { defineMutation, useQueryCache } from '@pinia/colada';

import {
    type AuthCredentials,
    type MediaCheckRequest,
    type PasswordChangeRequest,
    type UpdateUserPatch,
    changePassword,
    checkMedia,
    deleteAccount,
    deleteRoom,
    login,
    logout,
    register,
    setDisplayName,
    unlinkOidc,
    updateUser,
} from './http';
import { queryKeys } from './queries';

// Session + owned rooms go stale together: ['me'] prefix-matches both
// ['me'] and ['me', 'rooms'].
function invalidateSession(): void {
    void useQueryCache().invalidateQueries({ key: [...queryKeys.me] });
}

// POST /api/auth/login: session identity changes, refresh it and rooms.
export const useLoginMutation = defineMutation({
    mutation: (vars: AuthCredentials) => login(vars),
    onSuccess: () => invalidateSession(),
});

// POST /api/auth/register: same staleness as login.
export const useRegisterMutation = defineMutation({
    mutation: (vars: AuthCredentials) => register(vars),
    onSuccess: () => invalidateSession(),
});

// POST /api/auth/logout: the session is gone, refresh it and rooms.
export const useLogoutMutation = defineMutation({
    mutation: () => logout(),
    onSuccess: () => invalidateSession(),
});

// POST /api/account/password: other sessions are revoked, but this one
// survives; refresh it so hasPassword/loginMethods stay correct.
export const useChangePasswordMutation = defineMutation({
    mutation: (vars: PasswordChangeRequest) => changePassword(vars),
    onSuccess: () => invalidateSession(),
});

// POST /api/account/display-name: the session name changes, refresh it.
export const useSetDisplayNameMutation = defineMutation({
    mutation: (vars: string | null) => setDisplayName(vars),
    onSuccess: () => invalidateSession(),
});

// DELETE /api/account: the session is gone with the account.
export const useDeleteAccountMutation = defineMutation({
    mutation: (vars: { currentPassword?: string; typedUsername?: string }) => deleteAccount(vars),
    onSuccess: () => invalidateSession(),
});

// DELETE /api/auth/oidc/link: login methods change, refresh the session.
export const useUnlinkOidcMutation = defineMutation({
    mutation: (provider: string) => unlinkOidc(provider),
    onSuccess: () => invalidateSession(),
});

// DELETE /api/rooms/{id}: the room disappears from owned and admin lists.
export const useDeleteRoomMutation = defineMutation({
    mutation: (vars: { id: string; confirm: string }) => deleteRoom(vars.id, vars.confirm),
    onSuccess: () => {
        const cache = useQueryCache();
        void cache.invalidateQueries({ key: [...queryKeys.myRooms] });
        void cache.invalidateQueries({ key: [...queryKeys.adminRooms] });
    },
});

// PATCH /api/admin/users/{uid}: role/disabled flags change in the table.
export const useUpdateUserMutation = defineMutation({
    mutation: (vars: { uid: string; patch: UpdateUserPatch }) => updateUser(vars.uid, vars.patch),
    onSuccess: () => {
        void useQueryCache().invalidateQueries({ key: [...queryKeys.adminUsers] });
    },
});

// POST /api/media/check: one-shot check, nothing cached to invalidate.
export const useCheckMediaMutation = defineMutation({
    mutation: (vars: MediaCheckRequest) => checkMedia(vars),
});

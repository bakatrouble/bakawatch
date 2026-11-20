// Active API client. This file is the single swap point: the real fetch
// client (./http) serves every HTTP endpoint, and room creation plus the
// playlist preview/import round-trips go over the WS RoomSocket
// (PLAN §2.3), so the mock layer is gone.
import {
    changePassword,
    checkMedia,
    deleteAccount,
    deleteRoom,
    getMe,
    listAllRooms,
    listMyRooms,
    listUsers,
    login,
    logout,
    register,
    setDisplayName,
    startOidcLink,
    startOidcLogin,
    unlinkOidc,
    updateUser,
} from './http';

export const api = {
    // GET /api/admin/users and GET /api/admin/rooms are real (A07, S03);
    // DELETE /api/rooms/{id} is real (T25).
    admin: { listUsers, updateUser, listAllRooms, deleteRoom },
    // register/login/logout/changePassword are real (A01, A02, A05);
    // startOidcLogin navigates to the real GET /api/auth/oidc/login (A04).
    // OIDC link is a navigation to GET /api/auth/oidc/link and unlink is
    // DELETE /api/auth/oidc/link (both real).
    auth: { register, login, logout, changePassword, startOidcLogin, startOidcLink, unlinkOidc },
    account: { setDisplayName, deleteAccount },
    me: { getMe },
    // POST /api/media/check is real (through ./http/media).
    playlist: { checkMedia },
    // DELETE /api/rooms/{id} is real (T25). Creation has no HTTP route:
    // room:join with no roomId creates with a server-generated slug (§2.8).
    rooms: { deleteRoom, listMyRooms },
};

export type {
    AdminApiUser,
    AdminRoomRow,
    AuthApiUser,
    AuthCredentials,
    DeleteAccountInput,
    MeApiResponse,
    MeApiUser,
    MediaCheckApiResponse,
    MediaCheckRequest,
    MyRoomRow,
    PasswordChangeRequest,
} from './http';
export type {
    AdminUser,
    ApiError as ApiErrorType,
    MediaCheckResult,
    MeResponse,
    RoomDetail,
} from './types';
export { ApiError } from './types';

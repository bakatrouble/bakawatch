// Active API client. This file is the single swap point: the real fetch
// client (./http) serves every HTTP endpoint, and room creation plus the
// playlist preview/import round-trips go over the WS RoomSocket.
import {
    changePassword,
    checkMedia,
    createRoom,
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
    // GET /api/admin/users and GET /api/admin/rooms are real;
    // DELETE /api/rooms/{id} is real.
    admin: { listUsers, updateUser, listAllRooms, deleteRoom },
    // register/login/logout/changePassword are real;
    // startOidcLogin navigates to the real GET /api/auth/oidc/login.
    // OIDC link is a navigation to GET /api/auth/oidc/link and unlink is
    // DELETE /api/auth/oidc/link (both real).
    auth: { register, login, logout, changePassword, startOidcLogin, startOidcLink, unlinkOidc },
    account: { setDisplayName, deleteAccount },
    me: { getMe },
    // POST /api/media/check is real (through ./http/media).
    playlist: { checkMedia },
    // POST /api/rooms creates (custom or random slug); the room is then joined
    // over the socket. DELETE /api/rooms/{id} is real.
    rooms: { createRoom, deleteRoom, listMyRooms },
};

export type {
    AuthCredentials,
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

// Real HTTP client for the backend routes that exist.
// Split by area; this barrel re-exports every name the original http.ts
// module exported so nothing outside this folder changes.

export type {
    DeleteAccountInput,
    MeApiResponse,
    MeApiUser,
    PasswordChangeRequest,
} from './account';
export { changePassword, deleteAccount, getMe, setDisplayName } from './account';
export type { AdminApiUser, AdminRoomRow, UpdateUserPatch } from './admin';
export { listAllRooms, listUsers, updateUser } from './admin';
export type { AuthApiUser, AuthCredentials } from './auth';
export {
    getPasswordPolicy,
    isAuthUser,
    login,
    logout,
    register,
    startOidcLink,
    startOidcLogin,
    unlinkOidc,
} from './auth';
export type {
    MediaCheckApiResponse,
    MediaCheckFailure,
    MediaCheckRequest,
    MediaCheckSuccess,
} from './media';
export { checkMedia } from './media';
export {
    addPlaylistLocal,
    addPlaylistUrl,
    importPlaylist,
    movePlaylistItem,
    removePlaylistItem,
    renamePlaylistItem,
    retryPlaylistItem,
} from './playlist';
export type { ProblemError } from './problem';
export { PROBLEM_TYPE, problemFrom, problemText } from './problem';
export type { MyRoomRow } from './rooms';
export { createRoom, deleteRoom, listMyRooms } from './rooms';
export { API_BASE, networkError } from './shared';

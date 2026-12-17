// Real HTTP client for the backend routes that exist.
// Split by area; this barrel re-exports every name the original http.ts
// module exported so nothing outside this folder changes.

export type { PasswordChangeRequest } from './account';
export { changePassword, deleteAccount, getMe, setDisplayName } from './account';
export type { UpdateUserPatch } from './admin';
export { listAllRooms, listUsers, updateUser } from './admin';
export type { AuthCredentials } from './auth';
export {
    getPasswordPolicy,
    login,
    logout,
    register,
    startOidcLink,
    startOidcLogin,
    unlinkOidc,
} from './auth';
export type { MediaCheckRequest } from './media';
export { checkMedia } from './media';
export {
    addPlaylistLocal,
    addPlaylistUrl,
    importPlaylist,
    movePlaylistItem,
    removePlaylistItem,
    retryPlaylistItem,
} from './playlist';
export { PROBLEM_TYPE, problemFrom, problemText } from './problem';
export type { MyRoomRow } from './my-rooms';
export { listMyRooms } from './my-rooms';
export { createRoom, deleteRoom } from './rooms';
export { API_BASE, networkError } from './shared';

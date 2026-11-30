// Shared contracts for the mock API client.
// Shapes mirror HTTP endpoints and WS messages so the real
// client can replace the mock without changing call sites.

type SiteRole = 'user' | 'admin';

type PlaybackMode = 'direct' | 'relay';

export class ApiError extends Error {
    code: string;

    constructor(code: string, message: string) {
        super(message);
        this.name = 'ApiError';
        this.code = code;
    }
}

// POST /api/media/check
export interface MediaCheckResult {
    playable: boolean;
    url: string;
    title: string;
    playbackMode: PlaybackMode;
    reason?: string;
    message?: string;
}

// playlist:preview:result entry
export interface PlaylistPreviewEntry {
    entryId: string;
    index: number;
    title: string;
    durationSeconds?: number;
    isLive: boolean;
    duplicate: boolean;
    unavailable?: string;
    thumbnailUrl?: string;
}

interface RoomSummary {
    id: string;
    slug: string;
    isOwner: boolean;
    itemCount: number;
}

export interface PlaylistItem {
    id: string;
    name: string;
    durationSeconds?: number;
    isLive: boolean;
}

export interface RoomDetail extends RoomSummary {
    items: PlaylistItem[];
}

// One linked OIDC identity of an account, with its link time (unix seconds).
// The wire is an RFC 3339 instant; the list shows it as a local date.
interface AdminIdentityLink {
    provider: string;
    linkedAt: string;
}

export interface AdminUser {
    uid: string;
    username: string;
    role: SiteRole;
    disabled: boolean;
    loginMethods: string[];
    identities: AdminIdentityLink[];
}

// GET /api/me
export interface MeResponse {
    userId: string | null;
    username: string | null;
    displayName: string | null;
    role: SiteRole | null;
    loginMethods: string[];
    hasPassword: boolean;
    canCreateRooms: boolean;
    canChooseSlug: boolean;
}

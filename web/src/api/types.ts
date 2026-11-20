// Shared contracts for the mock API client.
// Shapes mirror PLAN §2.2 HTTP endpoints and §2.3 WS messages so the real
// client can replace the mock without changing call sites.

export type SiteRole = 'user' | 'admin';

export type PlaybackMode = 'direct' | 'relay';

export class ApiError extends Error {
    code: string;

    constructor(code: string, message: string) {
        super(message);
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

// playlist:preview:result entry (PLAN §2.9)
export interface PlaylistPreviewEntry {
    entryId: string;
    index: number;
    title: string;
    durationSeconds?: number;
    isLive: boolean;
    duplicate: boolean;
    unavailable?: string;
}

// playlist:preview:result (PLAN §2.9)
export interface PlaylistPreview {
    previewId: string;
    entries: PlaylistPreviewEntry[];
    truncated: boolean;
    totalCount: number;
}

export interface ImportEntryIssue {
    entryId: string;
    reason: string;
}

// playlist:import:result (PLAN §2.9)
export interface ImportResult {
    added: string[];
    skipped: ImportEntryIssue[];
    failed: ImportEntryIssue[];
}

export interface RoomSummary {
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

export interface AdminUser {
    uid: string;
    username: string;
    role: SiteRole;
    disabled: boolean;
    loginMethods: string[];
}

// GET /api/me (PLAN §2.2)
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

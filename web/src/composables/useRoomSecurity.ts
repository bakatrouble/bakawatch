// Owner room security: join password set/clear, default join
// role, and the public roomSecurity state. The room page owns one instance
// (subscriptions register on the W03 client there, like usePlaylist) and
// passes it to RoomSettings. Settings go through
// PATCH /api/rooms/{id}/settings; admission changes merge into the local
// state; server rejections surface inline and through the page's
// room:error line.
import { onUnmounted, ref } from 'vue';
import {
    type AnonymousRoomPair,
    patchRoomSettings,
    type RoomSnapshotPayload,
} from '../api/http/rooms';
import { ApiError } from '../api/types';
import {
    DEFAULT_SPONSOR_SETTINGS,
    parseSponsorSettings,
    type SponsorBlockSettings,
    type SponsorMode,
} from '../player/sponsorblock';
import type { RoomSocket, WireMessage } from '../realtime/ws';
import { parseRoomErrorText, unwrapPayload } from './usePlaylist';

export type DefaultJoinRole = 'guest' | 'moderator';

// Per-room YouTube IFrame override. Null means "server default".
export type YoutubeIframeOverride = boolean | null;

export interface RoomSecurity {
    joinPasswordEnabled: boolean;
    joinPasswordUpdatedAt: string | null;
    admissionVersion: number;
    defaultJoinRole: DefaultJoinRole;
}

export const defaultRoomSecurity: RoomSecurity = {
    joinPasswordEnabled: false,
    joinPasswordUpdatedAt: null,
    admissionVersion: 0,
    defaultJoinRole: 'guest',
};

function asRecord(value: unknown): Record<string, unknown> | null {
    return typeof value === 'object' && value !== null && !Array.isArray(value)
        ? (value as Record<string, unknown>)
        : null;
}

// Public roomSecurity from a room:snapshot or room:admission:changed frame
// Either a nested `roomSecurity` object, the admission
// `security` object, or the same fields flat. Partial so snapshots and
// admission frames merge; unknown shapes yield no update, never a reset.
export function extractRoomSecurity(message: WireMessage): Partial<RoomSecurity> {
    const frame = unwrapPayload(message);
    const source = asRecord(frame.roomSecurity) ?? asRecord(frame.security) ?? frame;
    const partial: Partial<RoomSecurity> = {};
    if (typeof source.joinPasswordEnabled === 'boolean') {
        partial.joinPasswordEnabled = source.joinPasswordEnabled;
    }
    if (typeof source.joinPasswordUpdatedAt === 'string' || source.joinPasswordUpdatedAt === null) {
        partial.joinPasswordUpdatedAt = source.joinPasswordUpdatedAt;
    }
    if (typeof source.admissionVersion === 'number' && Number.isFinite(source.admissionVersion)) {
        partial.admissionVersion = Math.floor(source.admissionVersion);
    }
    if (source.defaultJoinRole === 'guest' || source.defaultJoinRole === 'moderator') {
        partial.defaultJoinRole = source.defaultJoinRole;
    }
    return partial;
}

// SponsorBlock settings patch (SYNC-259): absent parts keep their value.
export interface SponsorBlockPatchInput {
    enabled?: boolean;
    categories?: Record<string, SponsorMode>;
}

export interface RoomSecurityOptions {
    getRoomId: () => string;
    // Anonymous browser-kept pair, sent only when there is no session.
    getAnonymousPair?: () => AnonymousRoomPair | null;
    // Called with the new room id after a slug rename succeeds.
    onRoomRenamed?: (nextId: string) => void;
}

export function useRoomSecurity(socket: RoomSocket, options: RoomSecurityOptions | (() => string)) {
    const resolved: RoomSecurityOptions =
        typeof options === 'function' ? { getRoomId: options } : options;
    const security = ref<RoomSecurity>({ ...defaultRoomSecurity });
    const settingsError = ref('');
    const settingsPending = ref(false);
    // Effective IFrame value + raw override from room:snapshot.
    const youtubeIframe = ref(false);
    const youtubeIframeOverride = ref<YoutubeIframeOverride>(null);
    // Room display name from room:snapshot (null when unset). The
    // slug stays the room id; the name never leaves this tab.
    const displayName = ref<string | null>(null);
    // Current room slug from room:snapshot (the rename target moves
    // here, so the page can navigate after an upgrade).
    const slug = ref<string | null>(null);
    // SponsorBlock settings from room:snapshot (SYNC-259); defaults until one arrives.
    const sponsorBlock = ref<SponsorBlockSettings>(DEFAULT_SPONSOR_SETTINGS);

    function markPending(): void {
        settingsError.value = '';
        settingsPending.value = true;
    }

    function mergeSecurity(message: WireMessage): void {
        const partial = extractRoomSecurity(message);
        if (Object.keys(partial).length > 0) {
            security.value = { ...security.value, ...partial };
        }
        // Track the room slug so the settings form pre-fills it and
        // the page can navigate after an upgrade.
        const frame = unwrapPayload(message);
        if (typeof frame.roomId === 'string' && frame.roomId !== '') {
            slug.value = frame.roomId;
        }
        const sponsor = parseSponsorSettings(frame.sponsorBlock);
        if (sponsor) {
            sponsorBlock.value = sponsor;
        }
        // Snapshot-only fields (admission frames carry no change).
        if (typeof frame.youtubeIframe === 'boolean') {
            youtubeIframe.value = frame.youtubeIframe;
        }
        if (
            frame.youtubeIframeOverride === null ||
            typeof frame.youtubeIframeOverride === 'boolean'
        ) {
            youtubeIframeOverride.value = frame.youtubeIframeOverride;
        }
        // displayName rides room:snapshot (null when unset). A blank
        // name falls back to the slug, same as the header helper.
        if (typeof frame.displayName === 'string') {
            displayName.value = frame.displayName.trim() === '' ? null : frame.displayName;
        } else if (frame.displayName === null) {
            displayName.value = null;
        }
    }

    // room:admission:changed: the owner op landed, so resolve the
    // pending send and clear any rejection shown inline.
    function onAdmissionChanged(message: WireMessage): void {
        mergeSecurity(message);
        settingsPending.value = false;
        settingsError.value = '';
    }

    // Attribute a room:error to the in-flight PATCH, if any. Unrelated
    // errors still reach the room page's own subscription.
    function onRoomError(message: WireMessage): void {
        if (!settingsPending.value) {
            return;
        }
        settingsError.value = parseRoomErrorText(message) ?? 'room-error';
        settingsPending.value = false;
    }

    const offSnapshot = socket.on('room:snapshot', mergeSecurity);
    const offAdmission = socket.on('room:admission:changed', onAdmissionChanged);
    const offError = socket.on('room:error', onRoomError);

    function dispose(): void {
        offSnapshot();
        offAdmission();
        offError();
    }

    onUnmounted(dispose);

    // Merge the PATCH answer the same way snapshot fan-out merges: the
    // server fans out the same payload right after persisting, so this is
    // idempotent with the socket update that follows.
    function mergePatchResponse(response: RoomSnapshotPayload): void {
        mergeSecurity({
            type: 'room:snapshot',
            roomId: response.roomId,
            payload: response,
        } as unknown as WireMessage);
    }

    // PATCH /api/rooms/{id}/settings: absent fields stay, null
    // clears the tri-state ones. Returns false without sending when the
    // call is offline-busy; rejections land in settingsError.
    async function sendPatch(fields: {
        joinPassword?: string | null;
        defaultRole?: DefaultJoinRole | null;
        youtubeIframe?: YoutubeIframeOverride;
        displayName?: string | null;
        slug?: string;
        sponsorBlock?: SponsorBlockPatchInput;
    }): Promise<boolean> {
        if (settingsPending.value) {
            return false;
        }
        const roomId = resolved.getRoomId();
        if (roomId === '') {
            return false;
        }
        markPending();
        let response: RoomSnapshotPayload;
        try {
            response = await patchRoomSettings(
                roomId,
                fields,
                resolved.getAnonymousPair?.() ?? null,
            );
        } catch (error) {
            settingsPending.value = false;
            settingsError.value =
                error instanceof ApiError ? error.message : 'Could not reach the server.';
            return false;
        }
        mergePatchResponse(response);
        settingsPending.value = false;
        settingsError.value = '';
        if (typeof fields.slug === 'string' && response.roomId !== roomId) {
            resolved.onRoomRenamed?.(response.roomId);
        }
        return true;
    }

    // joinPassword set: null clears, a string sets.
    async function setPassword(password: string): Promise<boolean> {
        if (password === '') {
            return false;
        }
        return sendPatch({ joinPassword: password });
    }

    // joinPassword clear: null clears the gate.
    async function clearPassword(): Promise<boolean> {
        return sendPatch({ joinPassword: null });
    }

    // defaultRole set: guest or moderator only.
    async function setDefaultRole(role: DefaultJoinRole): Promise<boolean> {
        if (role === security.value.defaultJoinRole) {
            return false;
        }
        return sendPatch({ defaultRole: role });
    }

    // youtubeIframe set: true/false pins the room, null clears
    // back to the server default.
    async function setYoutubeIframe(enabled: YoutubeIframeOverride): Promise<boolean> {
        if (enabled === youtubeIframeOverride.value) {
            return false;
        }
        return sendPatch({ youtubeIframe: enabled });
    }

    // displayName set: owner or moderator. The trimmed value goes
    // on the wire; a blank name clears back to the slug.
    async function setDisplayName(name: string): Promise<boolean> {
        const trimmed = name.trim();
        if (trimmed === displayName.value) {
            return false;
        }
        return sendPatch({ displayName: trimmed === '' ? null : trimmed });
    }

    // sponsorBlock set (owner only): the on/off switch and/or per-category modes.
    async function setSponsorBlock(patch: SponsorBlockPatchInput): Promise<boolean> {
        return sendPatch({ sponsorBlock: patch });
    }

    // slug set: signed-in owner only. Moves the room to the new
    // slug and makes it permanent; the page navigates to the new id.
    async function setSlug(next: string): Promise<boolean> {
        const trimmed = next.trim();
        if (trimmed === '' || trimmed === slug.value) {
            return false;
        }
        return sendPatch({ slug: trimmed });
    }

    return {
        security,
        settingsError,
        settingsPending,
        youtubeIframe,
        youtubeIframeOverride,
        displayName,
        slug,
        setPassword,
        clearPassword,
        setDefaultRole,
        setYoutubeIframe,
        setDisplayName,
        setSlug,
        sponsorBlock,
        setSponsorBlock,
        dispose,
    };
}

export type RoomSecurityController = ReturnType<typeof useRoomSecurity>;

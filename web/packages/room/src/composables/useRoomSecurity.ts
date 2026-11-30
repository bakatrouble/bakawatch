// Owner room security: join password set/clear, default join
// role, and the public roomSecurity state. The room page owns one instance
// (subscriptions register on the W03 client there, like usePlaylist) and
// passes it to RoomSettings. Settings go through
// PATCH /api/rooms/{id}/settings; admission changes merge into the local
// state; server rejections surface inline and through the page's
// room:error line.

import {
    type AnonymousRoomPair,
    type RoomSnapshotPayload,
    patchRoomSettings,
} from '@bakawatch/api/http/rooms.ts';
import type { RoomSocket, WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { ApiError } from '@bakawatch/api/types.ts';
import {
    DEFAULT_SPONSOR_SETTINGS,
    type SponsorBlockSettings,
    type SponsorMode,
    parseSponsorSettings,
} from '@bakawatch/player/sponsorblock.ts';
import { parseRoomErrorText, unwrapPayload } from '@bakawatch/playlist/composables/usePlaylist.ts';
import { onUnmounted, ref } from 'vue';

export type DefaultJoinRole = 'guest' | 'cohost';

// Per-room YouTube IFrame override. Null means "server default".
export type YoutubeIframeOverride = boolean | null;

interface RoomSecurity {
    joinPasswordEnabled: boolean;
    joinPasswordUpdatedAt: string | null;
    admissionVersion: number;
    defaultJoinRole: DefaultJoinRole;
}

const defaultRoomSecurity: RoomSecurity = {
    admissionVersion: 0,
    defaultJoinRole: 'guest',
    joinPasswordEnabled: false,
    joinPasswordUpdatedAt: null,
};

function asRecord(value: unknown): Record<string, unknown> | null {
    return typeof value === 'object' && value !== null && !Array.isArray(value)
        ? (value as Record<string, unknown>)
        : null;
}

function copyJoinPassword(source: Record<string, unknown>, partial: Partial<RoomSecurity>): void {
    if (typeof source.joinPasswordEnabled === 'boolean') {
        partial.joinPasswordEnabled = source.joinPasswordEnabled;
    }
    if (typeof source.joinPasswordUpdatedAt === 'string' || source.joinPasswordUpdatedAt === null) {
        partial.joinPasswordUpdatedAt = source.joinPasswordUpdatedAt;
    }
}

function copyAdmissionVersion(
    source: Record<string, unknown>,
    partial: Partial<RoomSecurity>,
): void {
    if (typeof source.admissionVersion === 'number' && Number.isFinite(source.admissionVersion)) {
        partial.admissionVersion = Math.floor(source.admissionVersion);
    }
}

function copyDefaultJoinRole(
    source: Record<string, unknown>,
    partial: Partial<RoomSecurity>,
): void {
    if (source.defaultJoinRole === 'guest' || source.defaultJoinRole === 'cohost') {
        partial.defaultJoinRole = source.defaultJoinRole;
    }
}

// Public roomSecurity from a room:snapshot or room:admission:changed frame
// Either a nested `roomSecurity` object, the admission
// `security` object, or the same fields flat. Partial so snapshots and
// admission frames merge; unknown shapes yield no update, never a reset.
function extractRoomSecurity(message: WireMessage): Partial<RoomSecurity> {
    const frame = unwrapPayload(message);
    const source = asRecord(frame.roomSecurity) ?? asRecord(frame.security) ?? frame;
    const partial: Partial<RoomSecurity> = {};
    copyJoinPassword(source, partial);
    copyAdmissionVersion(source, partial);
    copyDefaultJoinRole(source, partial);
    return partial;
}

// SponsorBlock settings patch: absent parts keep their value.
interface SponsorBlockPatchInput {
    enabled?: boolean;
    categories?: Record<string, SponsorMode>;
}

interface RoomSecurityOptions {
    getRoomId: () => string;
    // Anonymous browser-kept pair, sent only when there is no session.
    getAnonymousPair?: () => AnonymousRoomPair | null;
    // Called with the new room id after a slug rename succeeds.
    onRoomRenamed?: (nextId: string) => void;
}

interface PatchFields {
    joinPassword?: string | null;
    defaultRole?: DefaultJoinRole | null;
    youtubeIframe?: YoutubeIframeOverride;
    displayName?: string | null;
    slug?: string;
    sponsorBlock?: SponsorBlockPatchInput;
}

class RoomSecurityState {
    readonly security = ref<RoomSecurity>({ ...defaultRoomSecurity });
    readonly settingsError = ref('');
    readonly settingsPending = ref(false);
    // Raw IFrame override from room:snapshot.
    readonly youtubeIframeOverride = ref<YoutubeIframeOverride>(null);
    // Room display name from room:snapshot (null when unset). The
    // slug stays the room id; the name never leaves this tab.
    readonly displayName = ref<string | null>(null);
    // Current room slug from room:snapshot (the rename target moves
    // here, so the page can navigate after an upgrade).
    readonly slug = ref<string | null>(null);
    // SponsorBlock settings from room:snapshot; defaults until one arrives.
    readonly sponsorBlock = ref<SponsorBlockSettings>(DEFAULT_SPONSOR_SETTINGS);

    private readonly resolved: RoomSecurityOptions;
    private readonly offSnapshot: () => void;
    private readonly offAdmission: () => void;
    private readonly offError: () => void;

    constructor(socket: RoomSocket, options: RoomSecurityOptions | (() => string)) {
        this.resolved = typeof options === 'function' ? { getRoomId: options } : options;
        this.offSnapshot = socket.on('room:snapshot', (message) => {
            this.mergeSecurity(message);
        });
        this.offAdmission = socket.on('room:admission:changed', (message) => {
            this.onAdmissionChanged(message);
        });
        this.offError = socket.on('room:error', (message) => {
            this.onRoomError(message);
        });
        onUnmounted(() => {
            this.dispose();
        });
    }

    markPending(): void {
        this.settingsError.value = '';
        this.settingsPending.value = true;
    }

    mergeSecurity(message: WireMessage): void {
        const partial = extractRoomSecurity(message);
        this.applyPartial(partial);
        // Track the room slug so the settings form pre-fills it and
        // the page can navigate after an upgrade.
        const frame = unwrapPayload(message);
        this.mergeSnapshotFields(frame);
    }

    // room:admission:changed: the owner op landed, so resolve the
    // pending send and clear any rejection shown inline.
    onAdmissionChanged(message: WireMessage): void {
        this.mergeSecurity(message);
        this.settingsPending.value = false;
        this.settingsError.value = '';
    }

    // Attribute a room:error to the in-flight PATCH, if any. Unrelated
    // errors still reach the room page's own subscription.
    onRoomError(message: WireMessage): void {
        if (!this.settingsPending.value) {
            return;
        }
        this.settingsError.value = parseRoomErrorText(message) ?? 'room-error';
        this.settingsPending.value = false;
    }

    dispose(): void {
        this.offSnapshot();
        this.offAdmission();
        this.offError();
    }

    // Merge the PATCH answer the same way snapshot fan-out merges: the
    // server fans out the same payload right after persisting, so this is
    // idempotent with the socket update that follows.
    mergePatchResponse(response: RoomSnapshotPayload): void {
        this.mergeSecurity({
            payload: response,
            roomId: response.roomId,
            type: 'room:snapshot',
        } as unknown as WireMessage);
    }

    // PATCH /api/rooms/{id}/settings: absent fields stay, null
    // clears the tri-state ones. Returns false without sending when the
    // call is offline-busy; rejections land in settingsError.
    async sendPatch(fields: PatchFields): Promise<boolean> {
        if (this.settingsPending.value) {
            return false;
        }
        const roomId = this.resolved.getRoomId();
        if (roomId === '') {
            return false;
        }
        this.markPending();
        const response = await this.requestPatch(roomId, fields);
        return this.finishPatch(response, roomId, fields);
    }

    // joinPassword set: null clears, a string sets.
    async setPassword(password: string): Promise<boolean> {
        if (password === '') {
            return false;
        }
        return this.sendPatch({ joinPassword: password });
    }

    // joinPassword clear: null clears the gate.
    async clearPassword(): Promise<boolean> {
        return this.sendPatch({ joinPassword: null });
    }

    // defaultRole set: guest or co-host only.
    async setDefaultRole(role: DefaultJoinRole): Promise<boolean> {
        if (role === this.security.value.defaultJoinRole) {
            return false;
        }
        return this.sendPatch({ defaultRole: role });
    }

    // youtubeIframe set: true/false pins the room, null clears
    // back to the server default.
    async setYoutubeIframe(enabled: YoutubeIframeOverride): Promise<boolean> {
        if (enabled === this.youtubeIframeOverride.value) {
            return false;
        }
        return this.sendPatch({ youtubeIframe: enabled });
    }

    // displayName set: owner only. The trimmed value goes
    // on the wire; a blank name clears back to the slug.
    async setDisplayName(name: string): Promise<boolean> {
        const trimmed = name.trim();
        if (trimmed === this.displayName.value) {
            return false;
        }
        return this.sendPatch({ displayName: trimmed === '' ? null : trimmed });
    }

    // sponsorBlock set (owner only): the on/off switch and/or per-category modes.
    async setSponsorBlock(patch: SponsorBlockPatchInput): Promise<boolean> {
        return this.sendPatch({ sponsorBlock: patch });
    }

    // slug set: signed-in owner only. Moves the room to the new
    // slug and makes it permanent; the page navigates to the new id.
    async setSlug(next: string): Promise<boolean> {
        const trimmed = next.trim();
        if (trimmed === '' || trimmed === this.slug.value) {
            return false;
        }
        return this.sendPatch({ slug: trimmed });
    }

    private applyPartial(partial: Partial<RoomSecurity>): void {
        if (Object.keys(partial).length > 0) {
            this.security.value = { ...this.security.value, ...partial };
        }
    }

    private mergeSnapshotFields(frame: Record<string, unknown>): void {
        this.mergeRoomId(frame.roomId);
        this.mergeSponsor(frame.sponsorBlock);
        // Snapshot-only fields (admission frames carry no change).
        this.mergeYoutubeIframe(frame.youtubeIframeOverride);
        // displayName rides room:snapshot (null when unset). A blank
        // name falls back to the slug, same as the header helper.
        this.mergeDisplayName(frame.displayName);
    }

    private mergeRoomId(value: unknown): void {
        if (typeof value === 'string' && value !== '') {
            this.slug.value = value;
        }
    }

    private mergeSponsor(raw: unknown): void {
        const sponsor = parseSponsorSettings(raw);
        if (sponsor) {
            this.sponsorBlock.value = sponsor;
        }
    }

    private mergeYoutubeIframe(value: unknown): void {
        if (value === null || typeof value === 'boolean') {
            this.youtubeIframeOverride.value = value;
        }
    }

    private mergeDisplayName(value: unknown): void {
        if (typeof value === 'string') {
            this.displayName.value = value.trim() === '' ? null : value;
        } else if (value === null) {
            this.displayName.value = null;
        }
    }

    private async requestPatch(
        roomId: string,
        fields: PatchFields,
    ): Promise<RoomSnapshotPayload | null> {
        try {
            return await patchRoomSettings(
                roomId,
                fields,
                this.resolved.getAnonymousPair?.() ?? null,
            );
        } catch (error_) {
            this.settingsPending.value = false;
            this.settingsError.value =
                error_ instanceof ApiError ? error_.message : 'Could not reach the server.';
            return null;
        }
    }

    private finishPatch(
        response: RoomSnapshotPayload | null,
        roomId: string,
        fields: PatchFields,
    ): boolean {
        if (response === null) {
            return false;
        }
        this.mergePatchResponse(response);
        this.settingsPending.value = false;
        this.settingsError.value = '';
        if (typeof fields.slug === 'string' && response.roomId !== roomId) {
            this.resolved.onRoomRenamed?.(response.roomId);
        }
        return true;
    }
}

export function useRoomSecurity(socket: RoomSocket, options: RoomSecurityOptions | (() => string)) {
    return new RoomSecurityState(socket, options);
}

export type RoomSecurityController = ReturnType<typeof useRoomSecurity>;

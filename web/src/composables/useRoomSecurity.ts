// Owner room security (PLAN §2.4): join password set/clear, default join
// role, and the public roomSecurity state. The room page owns one instance
// (subscriptions register on the W03 client there, like usePlaylist) and
// passes it to RoomSettings. Admission changes merge into the local state;
// server rejections surface inline and through the page's room:error line.
import { onUnmounted, ref } from 'vue';
import type { RoomSocket, WireMessage } from '../realtime/ws';
import { parseRoomErrorText, unwrapPayload } from './usePlaylist';

export type DefaultJoinRole = 'guest' | 'moderator';

// SYNC-115: per-room YouTube IFrame override. Null means "server default".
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
// (PLAN §2.3, §2.4): either a nested `roomSecurity` object or the same
// fields flat. Partial so snapshots and admission frames merge; unknown
// shapes yield no update, never a reset.
export function extractRoomSecurity(message: WireMessage): Partial<RoomSecurity> {
    const frame = unwrapPayload(message);
    const source = asRecord(frame.roomSecurity) ?? frame;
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

export function useRoomSecurity(socket: RoomSocket, getRoomId: () => string) {
    const security = ref<RoomSecurity>({ ...defaultRoomSecurity });
    const settingsError = ref('');
    const settingsPending = ref(false);
    // SYNC-115: effective IFrame value + raw override from room:snapshot.
    const youtubeIframe = ref(false);
    const youtubeIframeOverride = ref<YoutubeIframeOverride>(null);
    // SYNC-150: room display name from room:snapshot (null means the slug
    // shows). The slug stays the room id; the name never leaves this tab.
    const displayName = ref<string | null>(null);
    // SYNC-161: current room slug from room:snapshot (the rename target moves
    // here, so the page can navigate after an upgrade).
    const slug = ref<string | null>(null);

    function send(type: string, fields: Record<string, unknown>): boolean {
        return socket.send({ type, roomId: getRoomId(), ...fields });
    }

    function mergeSecurity(message: WireMessage): void {
        const partial = extractRoomSecurity(message);
        if (Object.keys(partial).length > 0) {
            security.value = { ...security.value, ...partial };
        }
        // SYNC-161: track the room slug so the settings form pre-fills it and
        // the page can navigate after an upgrade.
        const frame = unwrapPayload(message);
        if (typeof frame.roomId === 'string' && frame.roomId !== '') {
            slug.value = frame.roomId;
        }
        // SYNC-115: snapshot-only fields (admission frames carry no change).
        if (typeof frame.youtubeIframe === 'boolean') {
            youtubeIframe.value = frame.youtubeIframe;
        }
        if (
            frame.youtubeIframeOverride === null ||
            typeof frame.youtubeIframeOverride === 'boolean'
        ) {
            youtubeIframeOverride.value = frame.youtubeIframeOverride;
        }
        // SYNC-150: displayName rides room:snapshot (null when unset). A blank
        // name falls back to the slug, same as the header helper.
        if (typeof frame.displayName === 'string') {
            displayName.value = frame.displayName.trim() === '' ? null : frame.displayName;
        } else if (frame.displayName === null) {
            displayName.value = null;
        }
    }

    // room:admission:changed (PLAN §2.3): the owner op landed, so resolve the
    // pending send and clear any rejection shown inline.
    function onAdmissionChanged(message: WireMessage): void {
        mergeSecurity(message);
        settingsPending.value = false;
        settingsError.value = '';
    }

    // Attribute a room:error to the in-flight password/role send, if any.
    // Unrelated errors still reach the room page's own subscription.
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

    function markPending(): void {
        settingsError.value = '';
        settingsPending.value = true;
    }

    function markOffline(): void {
        settingsPending.value = false;
        settingsError.value = 'Not connected.';
    }

    // room:password:set {password} (PLAN §2.3).
    function setPassword(password: string): boolean {
        if (password === '') {
            return false;
        }
        markPending();
        if (!send('room:password:set', { password })) {
            markOffline();
            return false;
        }
        return true;
    }

    // room:password:clear {} (PLAN §2.3).
    function clearPassword(): boolean {
        markPending();
        if (!send('room:password:clear', {})) {
            markOffline();
            return false;
        }
        return true;
    }

    // room:default-role:set {role} (PLAN §2.3): guest or moderator only.
    function setDefaultRole(role: DefaultJoinRole): boolean {
        if (role === security.value.defaultJoinRole) {
            return false;
        }
        markPending();
        if (!send('room:default-role:set', { role })) {
            markOffline();
            return false;
        }
        return true;
    }

    // room:youtube-iframe:set {enabled} (SYNC-115): true/false pins the
    // room, null clears back to the server default. Null must ride as an
    // explicit field (not an omitted one) so the server clears the override.
    function setYoutubeIframe(enabled: YoutubeIframeOverride): boolean {
        if (enabled === youtubeIframeOverride.value) {
            return false;
        }
        markPending();
        if (!send('room:youtube-iframe:set', { enabled })) {
            markOffline();
            return false;
        }
        return true;
    }

    // room:display-name:set {displayName} (SYNC-150): owner or moderator.
    // The trimmed value goes on the wire; a blank name clears back to the
    // slug. Null must ride as an explicit field (not an omitted one) so the
    // server clears the name — like the YouTube override above.
    function setDisplayName(name: string): boolean {
        const trimmed = name.trim();
        if (trimmed === displayName.value) {
            return false;
        }
        markPending();
        if (!send('room:display-name:set', { displayName: trimmed === '' ? null : trimmed })) {
            markOffline();
            return false;
        }
        return true;
    }

    // room:slug:set {slug} (SYNC-161): signed-in owner only. Moves the room
    // to the new slug and makes it permanent; the old slug stops resolving.
    function setSlug(next: string): boolean {
        const trimmed = next.trim();
        if (trimmed === '' || trimmed === slug.value) {
            return false;
        }
        markPending();
        if (!send('room:slug:set', { slug: trimmed })) {
            markOffline();
            return false;
        }
        return true;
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
        dispose,
    };
}

export type RoomSecurityController = ReturnType<typeof useRoomSecurity>;

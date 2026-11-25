// Room page: WS player, playlist/logs panel, users strip, owner/admin delete.
<script setup lang="ts">
    import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
    import { useRoute, useRouter } from 'vue-router';
    import type { RoomDetail } from '../api';
    import type { AnonymousRoomPair } from '../api/http/rooms';
    import RoomActionLog from '../components/logs/RoomActionLog.vue';
    import type { RoomPlayerApi } from '../components/player/RoomPlayer.vue';
    import RoomPlayer from '../components/player/RoomPlayer.vue';
    import LocalFilePicker from '../components/playlist/LocalFilePicker.vue';
    import PlaylistPanel from '../components/playlist/PlaylistPanel.vue';
    import DeleteRoomDialog from '../components/room/DeleteRoomDialog.vue';
    import JoinPasswordPrompt from '../components/room/JoinPasswordPrompt.vue';
    import RoomFooter from '../components/room/RoomFooter.vue';
    import RoomHeader from '../components/room/RoomHeader.vue';
    import RoomPresence from '../components/room/RoomPresence.vue';
    import RoomSettingsDialog from '../components/room/RoomSettingsDialog.vue';
    import RoomSheetHandle from '../components/room/RoomSheetHandle.vue';
    import RoomSheetPill from '../components/room/RoomSheetPill.vue';
    import RoomSidebarHead from '../components/room/RoomSidebarHead.vue';
    import RoomSkeleton from '../components/room/RoomSkeleton.vue';
    import RoomStage from '../components/room/RoomStage.vue';
    import RoomStageEmpty from '../components/room/RoomStageEmpty.vue';
    import '../components/room/RoomLayout.css';
    import { useBottomSheet } from '../composables/useBottomSheet';
    import { useBufferingWaitToast } from '../composables/useBufferingWaitToast';
    import { useConnectionToast } from '../composables/useConnectionToast';
    import { useLocalShare } from '../composables/useLocalShare';
    import { useLocalSourceRetry } from '../composables/useLocalSourceRetry';
    import { useMobileRoomLayout } from '../composables/useMobileRoomLayout';
    import { useParticipantModeration } from '../composables/useParticipantModeration';
    import {
        type PlaylistSnapshotItem,
        unwrapPayload,
        usePlaylist,
    } from '../composables/usePlaylist';
    import { usePresenceReporter } from '../composables/usePresenceReporter';
    import { useRoomDelete } from '../composables/useRoomDelete';
    import { useRoomActionToast, useRoomErrorToast } from '../composables/useRoomErrorToast';
    import { useRoomFeed } from '../composables/useRoomFeed';
    import { useRoomJoin } from '../composables/useRoomJoin';
    import { useRoomPlayback } from '../composables/useRoomPlayback';
    import { useRoomSecurity } from '../composables/useRoomSecurity';
    import { useRoomSidePanel } from '../composables/useRoomSidePanel';
    import { useRoomToast } from '../composables/useRoomToast';
    import { useSession } from '../composables/useSession';
    import { useSidebarCollapsed } from '../composables/useSidebarCollapsed';
    import { useSponsorBlockToasts } from '../composables/useSponsorBlockToasts';
    import { useViewerMediaPreferences } from '../composables/useViewerMediaPreferences';
    import { providePlaybackRights } from '../player/playback-rights';
    import { toRoomRole } from '../player/sync';
    import type { RoomRole } from '../realtime/wire-types';
    import { ensureAnonymousIdentity, RoomSocket, type WireMessage } from '../realtime/ws';

    const route = useRoute();
    const router = useRouter();
    const { session, fetchMe } = useSession();
    const socket = new RoomSocket();
    const playlist = usePlaylist(socket, () => roomId.value, useRoomActionToast());
    const localShare = useLocalShare(socket, () => roomId.value);
    // Anonymous callers prove identity with the browser-kept pair, the same
    // identity the socket join uses; logged-in users send nothing.
    const getAnonymousPair = (): AnonymousRoomPair | null => {
        if (session.value.status !== 'anonymous' || selfUid.value === null) {
            return null;
        }
        const identity = ensureAnonymousIdentity();
        if (identity.uid !== selfUid.value) {
            return null;
        }
        return { userId: identity.uid, userSecret: identity.secret };
    };
    const security = useRoomSecurity(socket, {
        getRoomId: () => roomId.value,
        getAnonymousPair,
        // The rename answer carries the new room id; move the URL
        // with it the way the snapshot fan-out did for the WS path.
        onRoomRenamed: (nextId) => {
            room.value =
                room.value === null ? room.value : { ...room.value, id: nextId, slug: nextId };
            void router.replace({ name: 'room', params: { id: nextId } });
        },
    });
    // Room messages are toasts only; nothing sits above the player. The
    // socket's own room:error is toasted once, here; a room that no longer
    // exists sends the viewer home after the toast.
    useRoomErrorToast(socket, { onRoomMissing: () => void router.push('/') });
    const moderation = useParticipantModeration(() => roomId.value, getAnonymousPair);
    const toasts = useRoomToast();
    const connectionToast = useConnectionToast();

    const room = ref<RoomDetail | null>(null);
    const connected = ref(false);
    const creationPending = ref(false);
    const role = ref<RoomRole | null>(null);
    const selfUid = ref<string | null>(null);
    const playerRef = ref<RoomPlayerApi | null>(null);
    const { sidebarCollapsed, panelOpen, toggleSidebar } = useSidebarCollapsed();
    const headerRef = ref<{ focusToggle: () => void } | null>(null);
    const layoutRef = ref<HTMLElement | null>(null);
    const panelRef = ref<HTMLElement | null>(null);
    const sheetBodyRef = ref<HTMLElement | null>(null);
    // Narrow screens: the sidebar is a bottom sheet or a side panel, per the
    // device setting. Only the container differs between the two.
    const { sheetMode } = useMobileRoomLayout();
    const { mobilePanelOpen } = useRoomSidePanel({
        layoutEl: layoutRef,
        panelEl: panelRef,
        collapsed: sidebarCollapsed,
        focusToggle: () => headerRef.value?.focusToggle(),
        sheetMode,
    });
    const sheet = useBottomSheet({
        sheetEl: panelRef,
        layoutEl: layoutRef,
        bodyEl: sheetBodyRef,
        enabled: sheetMode,
        collapsed: sidebarCollapsed,
    });

    // The header toggle closes the sheet with the same animation as its X.
    function onToggleClick(): void {
        if (sheetMode.value && panelOpen.value) {
            sheet.close();
        } else {
            toggleSidebar();
        }
    }
    const panelTab = ref<'playlist' | 'logs'>('playlist');
    const settingsOpen = ref(false);
    const snapshotSeen = ref(false);

    const roomId = computed(() =>
        Array.isArray(route.params.id) ? (route.params.id[0] ?? '') : (route.params.id ?? ''),
    );

    const isOwner = computed(() => role.value === 'owner');
    const canMutate = computed(() => role.value === 'owner' || role.value === 'moderator');
    // Playback changes (play, pause, seek, speed) are server-gated to the same roles.
    providePlaybackRights(canMutate);
    // Owners, moderators (display name), and admins (YouTube) may open settings.
    const canSettings = computed(
        () => room.value !== null && (canMutate.value || session.value.role === 'admin'),
    );
    const canDelete = computed(
        () => room.value !== null && (isOwner.value || session.value.role === 'admin'),
    );

    const {
        needsPassword,
        passwordInvalid,
        onJoinRejected,
        onPasswordSubmit,
        onSnapshotSeen: onJoinSnapshotSeen,
    } = useRoomJoin(socket, () => roomId.value);
    const { confirmDelete, deleteBusy, deleteError, openDeleteDialog, onConfirmDelete } =
        useRoomDelete(() => room.value, router);

    const feed = useRoomFeed(
        () => playerRef.value,
        () => selfUid.value,
        (): PlaylistSnapshotItem[] =>
            (room.value?.items ?? []).map((item) => ({
                id: item.id,
                name: item.name,
                ingestStatus: 'ready',
                ingestError: null,
                isLive: item.isLive,
                sourceUrl: '',
                playableUrl: '',
                thumbnailUrl: null,
                author: null,
                mimeType: null,
                chapters: [],
                sponsorSegments: [],
            })),
        () => roomId.value,
    );

    const {
        panelItems,
        currentItem,
        currentName,
        advanceOnEndedId,
        currentSrc,
        isHls,
        roomRate,
        playback,
        youtubeIframe,
        presenceUsers,
        seekPreviewText,
        remotePointers,
        sponsor,
        sponsorMarks,
        onSnapshot,
        onCapabilities: onCapabilitiesFeed,
        onControl,
        onPresence,
        onClock: onClockFeed,
        onPlayerReady: feedOnPlayerReady,
    } = feed;
    const reporter = usePresenceReporter({
        socket,
        getRoomId: () => roomId.value,
        getPlayer: () => playerRef.value,
        isJoined: () => connected.value && snapshotSeen.value,
        // Every joined viewer reports its own presence (server: participant:update is open).
        canSend: () => true,
    });
    const {
        streams,
        captions,
        streamId: preferredStreamId,
        captionSelection: preferredCaption,
        preferredSrc,
        preferredAudioSrc,
        chooseStream,
        onPlayerReady: applyPrefsToPlayer,
    } = useViewerMediaPreferences({
        socket,
        getRoomId: () => roomId.value,
        getItemId: () => currentItem.value?.id ?? null,
        getSelfUid: () => selfUid.value,
        getPlayer: () => playerRef.value,
        canSend: () => canMutate.value,
    });
    // A switchable audio source (Jellyfin per-track master) wins over the
    // stream choice; a viewer's position follows the room's shared sync after
    // the swap, the same as after a fresh load.
    const playerSrc = computed(
        () => preferredAudioSrc.value ?? preferredSrc.value ?? currentSrc.value,
    );
    // A 403 on the local source remints the viewer capability once
    // per source load; the rotated token rebuilds the URL for the retry.
    useLocalSourceRetry(
        socket,
        () => roomId.value,
        () => playerSrc.value,
    );

    function handleSnapshot(message: WireMessage): void {
        onJoinSnapshotSeen();
        snapshotSeen.value = true;
        const createdId = onSnapshot(message);
        if (creationPending.value && createdId !== null) {
            creationPending.value = false;
            adoptRoomId(createdId);
        } else if (createdId !== null && createdId !== roomId.value && room.value !== null) {
            // The room moved (slug upgrade): adopt the new slug.
            adoptRoomId(createdId);
        }
    }

    // Sets the room's id and slug from the server and moves the URL with
    // them, so later sends and the delete dialog address the room.
    function adoptRoomId(id: string): void {
        if (room.value !== null) {
            room.value = { ...room.value, id, slug: id };
        }
        void router.replace({ name: 'room', params: { id } });
    }

    // The room moved to a new slug (sent on the old slug's channel): join
    // the new one and move the URL. The owner's own PATCH answer may have
    // moved already; the re-join is harmless then.
    function onSocketRenamed(message: WireMessage): void {
        const next = unwrapPayload(message).nextRoomId;
        if (typeof next !== 'string' || next === '') {
            return;
        }
        socket.rejoin(next);
        adoptRoomId(next);
    }

    function onCapabilities(message: WireMessage): void {
        const frame = unwrapPayload(message);
        const parsed = toRoomRole(frame);
        if (parsed) {
            role.value = parsed;
        } else if (frame.canMutate === true) {
            role.value = 'moderator';
        } else if (frame.canMutate === false) {
            role.value = 'guest';
        }
        if (room.value) {
            room.value.isOwner = role.value === 'owner';
        }
        // Keep the viewer capability (viewerToken + uid) for local-file
        // playback; covers the join mint and viewer:remint rotations.
        onCapabilitiesFeed(message);
    }

    // Playback/seek-preview/advance senders live in useRoomPlayback.
    const { sendPlayback, sendSeekPreview, sendCursorPoint, sendAdvanceEnded, sendSponsorCommand } =
        useRoomPlayback({
            socket,
            getRoomId: () => roomId.value,
            canSend: () => canMutate.value,
            isConnected: () => connected.value,
            isSnapshotSeen: () => snapshotSeen.value,
        });
    // SponsorBlock toasts (SYNC-259): Skipping/Skipped with owner and moderator actions.
    useSponsorBlockToasts({
        sponsor,
        canControl: () => canMutate.value,
        send: sendSponsorCommand,
    });

    // The buffering wait is a toast, not a player overlay: one in-progress
    // toast per wait, with the owner's release as its action.
    useBufferingWaitToast({
        playback: () => playback.value,
        presence: () => presenceUsers.value,
        selfUserId: () => selfUid.value,
        canRelease: () => role.value === 'owner',
        onRelease: () => sendPlayback('playback:play'),
    });

    function onPlayerReady(): void {
        feedOnPlayerReady();
        applyPrefsToPlayer();
    }

    async function handleRoomDeleted(): Promise<void> {
        confirmDelete.value = false;
        toasts.warning('Room deleted', 'This room was deleted.');
        await router.push('/');
    }

    // A moderator or the owner removed this viewer: say so on the landing
    // page and leave the room. The socket closes with the page.
    async function handleRoomKicked(): Promise<void> {
        toasts.warning('You were removed from this room');
        await router.push('/');
    }

    onMounted(() => {
        socket.onStatusChange = (status) => {
            connected.value = status === 'open';
            connectionToast.onStatus(status);
        };
        socket.on('room:snapshot', handleSnapshot);
        socket.on('room:control', onControl);
        socket.on('presence:batch', onPresence);
        socket.on('session:capabilities', onCapabilities);
        socket.on('session:clock', onClockFeed);
        socket.on('room:deleted', () => void handleRoomDeleted());
        socket.on('room:renamed', onSocketRenamed);
        socket.on('room:kicked', () => void handleRoomKicked());
        socket.on('room:join:rejected', onJoinRejected);
        void (async () => {
            const me = await fetchMe();
            const id =
                roomId.value === 'new' && route.query.create === 'random' ? '' : roomId.value;
            room.value = { id, slug: id, isOwner: false, itemCount: 0, items: [] };
            creationPending.value = roomId.value === 'new' && route.query.create === 'random';
            const target = creationPending.value ? '' : roomId.value;
            if (me.userId === null) {
                const identity = ensureAnonymousIdentity();
                selfUid.value = identity.uid;
                socket.connect({
                    roomId: target,
                    userId: identity.uid,
                    userSecret: identity.secret,
                    sessionKind: 'room',
                });
            } else {
                selfUid.value = me.userId;
                socket.connect({
                    roomId: target,
                    username:
                        (me.displayName ?? '').trim() !== ''
                            ? me.displayName
                            : (me.username ?? 'Member'),
                    sessionKind: 'room',
                });
            }
        })();
    });

    onBeforeUnmount(() => {
        connectionToast.dispose();
        toasts.dispose();
        socket.close();
    });

    defineExpose({ handleRoomDeleted });
</script>

<template>
    <div class="room-page">
        <local-file-picker />
        <room-header
            v-if="room"
            ref="headerRef"
            class="shrink-0"
            :slug="room.slug"
            :panel-open="panelOpen"
            :paused="playback?.paused ?? null"
            :media-name="currentItem?.name ?? 'None'"
            :media-author="currentItem?.author ?? null"
            :media-source-url="currentItem?.sourceUrl ?? ''"
            @toggle-panel="onToggleClick"
        />
        <template v-if="room">
            <div
                ref="layoutRef"
                class="room-layout"
                :class="{
                    'room-layout-sheet': sheetMode,
                    'room-layout-dragging': sheet.dragging.value,
                }"
                :style="sheet.layoutStyle.value"
            >
                <div class="room-track" :class="{ 'room-track-open': panelOpen }">
                    <div class="room-main" :inert="mobilePanelOpen">
                        <room-stage
                            :get-media-element="() => playerRef?.getMediaElement() ?? null"
                            :item-id="currentItem?.id ?? null"
                        >
                            <join-password-prompt
                                v-if="needsPassword"
                                :invalid="passwordInvalid"
                                @submit="onPasswordSubmit"
                            />
                            <template v-else>
                                <room-player
                                    v-if="currentSrc !== ''"
                                    ref="playerRef"
                                    class="size-full min-h-0"
                                    :src="playerSrc"
                                    :use-hls="isHls"
                                    :mime-type="currentItem?.mimeType ?? null"
                                    :chapters="currentItem?.chapters ?? []"
                                    :sponsor-marks="sponsorMarks"
                                    :playback-rate="roomRate"
                                    :room-id="roomId"
                                    :youtube-iframe="youtubeIframe"
                                    :source-url="currentItem?.sourceUrl ?? ''"
                                    :remote-seeker="seekPreviewText"
                                    :remote-pointers="remotePointers"
                                    :item-id="currentItem?.id ?? null"
                                    :advance-on-ended="advanceOnEndedId"
                                    :streams="streams"
                                    :captions="captions"
                                    :stream-id="preferredStreamId"
                                    :caption="preferredCaption"
                                    @ready="onPlayerReady"
                                    @stream-change="chooseStream"
                                    @local-play="sendPlayback('playback:play')"
                                    @local-pause="sendPlayback('playback:pause')"
                                    @local-seek="
                                        sendPlayback('playback:seek', Math.round($event * 1000))
                                    "
                                    @local-seek-progress="
                                        sendPlayback(
                                            'playback:seek',
                                            Math.round($event * 1000),
                                            true,
                                        )
                                    "
                                    @local-ended="sendAdvanceEnded"
                                    @presence-change="reporter.reportNow()"
                                    @seek-preview="sendSeekPreview"
                                    @cursor-point="sendCursorPoint"
                                />
                                <room-stage-empty v-else :name="currentName" :item="currentItem" />
                            </template>
                        </room-stage>
                    </div>
                    <aside
                        ref="panelRef"
                        class="room-sidebar"
                        :class="{ 'room-sidebar-collapsed': sidebarCollapsed }"
                        tabindex="-1"
                        :inert="sidebarCollapsed"
                    >
                        <!-- Bottom sheet only: the grab handle and the title row drag it. -->
                        <room-sheet-handle :grab="sheet.grab" />
                        <room-sidebar-head
                            :panel-tab="panelTab"
                            :room-id="roomId"
                            :can-mutate="canMutate"
                            :can-settings="canSettings"
                            @update:tab="panelTab = $event"
                            @settings-click="settingsOpen = true"
                            @close="sheet.close()"
                            @pointerdown="sheet.grab.pointerdown"
                            @pointermove="sheet.grab.pointermove"
                            @pointerup="sheet.grab.pointerup"
                            @pointercancel="sheet.grab.pointercancel"
                        />
                        <div ref="sheetBodyRef" class="room-sidebar-inner">
                            <div class="flex min-h-0 flex-1 flex-col">
                                <playlist-panel
                                    v-if="panelTab === 'playlist'"
                                    class="min-h-0 flex-1"
                                    :items="panelItems"
                                    :can-mutate="canMutate"
                                    :controller="playlist"
                                    :share="localShare"
                                />
                                <room-action-log
                                    v-else
                                    class="min-h-0 flex-1"
                                    :default-open="true"
                                />
                            </div>
                            <room-presence
                                :users="presenceUsers"
                                :viewer-role="role"
                                @set-role="moderation.setRole"
                                @kick="moderation.kick"
                            />
                        </div>
                    </aside>
                </div>
                <!-- Narrow screens: the visible strip of video closes the panel. -->
                <button
                    v-if="mobilePanelOpen"
                    type="button"
                    class="room-strip-close"
                    aria-label="Close panel"
                    @click="sidebarCollapsed = true"
                />
            </div>
            <room-settings-dialog
                v-if="canSettings"
                :controller="security"
                :is-owner="isOwner"
                :signed-in="session.userId !== null"
                :can-delete="canDelete"
                :open="settingsOpen"
                @close="settingsOpen = false"
                @delete-click="openDeleteDialog"
            />
            <delete-room-dialog
                v-if="confirmDelete"
                :slug="room.slug"
                :busy="deleteBusy"
                :server-error="deleteError"
                @close="confirmDelete = false"
                @confirm="onConfirmDelete"
            />
            <room-footer>
                <room-sheet-pill
                    :show="sheetMode && sidebarCollapsed"
                    :tab="panelTab"
                    :count="panelItems.length"
                    @pointerdown="sheet.pill.pointerdown"
                    @pointermove="sheet.pill.pointermove"
                    @pointerup="sheet.pill.pointerup"
                    @pointercancel="sheet.pill.pointercancel"
                    @click="sheet.pillClick(onToggleClick)"
                />
            </room-footer>
        </template>
        <room-skeleton v-else />
    </div>
</template>

<style scoped>
    @reference "../style.css";

    .room-page {
        @apply flex h-dvh min-h-0 w-full flex-col gap-3 p-3 sm:p-4;
    }

    /* The room layout rules live in components/room/RoomLayout.css. */
</style>

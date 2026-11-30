// Room page: WS player, playlist/logs panel, users strip, owner/admin delete.
<script setup lang="ts">
    import { computed, ref } from 'vue';
    import { useRoute, useRouter } from 'vue-router';
    import type { AnonymousRoomPair } from '../api/http/rooms';
    import AppFooter from '../components/common/AppFooter.vue';
    import SessionLoadError from '../components/common/SessionLoadError.vue';
    import type { RoomPlayerApi } from '../components/player/RoomPlayer.vue';
    import LocalFilePicker from '../components/playlist/LocalFilePicker.vue';
    import DeleteRoomDialog from '../components/room/DeleteRoomDialog.vue';
    import RoomHeader from '../components/room/RoomHeader.vue';
    import RoomPlayerArea from '../components/room/RoomPlayerArea.vue';
    import RoomSettingsDialog from '../components/room/RoomSettingsDialog.vue';
    import RoomSheetHandle from '../components/room/RoomSheetHandle.vue';
    import RoomSheetPill from '../components/room/RoomSheetPill.vue';
    import RoomSidebarBody from '../components/room/RoomSidebarBody.vue';
    import RoomSidebarHead from '../components/room/RoomSidebarHead.vue';
    import RoomSidebarResizer from '../components/room/RoomSidebarResizer.vue';
    import RoomSkeleton from '../components/room/RoomSkeleton.vue';
    import { useDevicePrefsStore } from '../stores/device-prefs';
    import '../components/room/RoomLayout.css';
    import { useBufferingWaitToast } from '../composables/useBufferingWaitToast';
    import { useLocalShare } from '../composables/useLocalShare';
    import { useLocalSourceRetry } from '../composables/useLocalSourceRetry';
    import { useParticipantModeration } from '../composables/useParticipantModeration';
    import { type PlaylistSnapshotItem, usePlaylist } from '../composables/usePlaylist';
    import { usePresenceReporter } from '../composables/usePresenceReporter';
    import { useRoomConnection } from '../composables/useRoomConnection';
    import { useRoomDelete } from '../composables/useRoomDelete';
    import { useRoomActionToast, useRoomErrorToast } from '../composables/useRoomErrorToast';
    import { useRoomFeed } from '../composables/useRoomFeed';
    import { useRoomJoin } from '../composables/useRoomJoin';
    import { useRoomPlayback } from '../composables/useRoomPlayback';
    import { useRoomSecurity } from '../composables/useRoomSecurity';
    import { useRoomShell } from '../composables/useRoomShell';
    import { useSession } from '../composables/useSession';
    import { useSponsorBlockToasts } from '../composables/useSponsorBlockToasts';
    import { useViewerMediaPreferences } from '../composables/useViewerMediaPreferences';
    import { providePlaybackRateSender, providePlaybackRights } from '../player/playback-rights';
    import { ensureAnonymousIdentity, RoomSocket } from '../realtime/ws';

    const route = useRoute();
    const router = useRouter();
    const { session, fetchMe } = useSession();
    const socket = new RoomSocket();
    // Connection state, role, and the frames the feed does not own; the page
    // binds the feature handlers below, before mount.
    const connection = useRoomConnection({ socket, route, router, session, fetchMe });
    const { room, roomId, connected, role, selfUid, snapshotSeen } = connection;
    const { isOwner, canMutate, canSettings, canDelete, sessionFailed, retrySession } = connection;

    const playlist = usePlaylist(socket, () => roomId.value, useRoomActionToast());
    const localShare = useLocalShare(
        socket,
        () => roomId.value,
        () => selfUid.value,
    );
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

    // The player's sync handle: the feed, the media preferences, and the
    // presence reporter all address the mounted player through it.
    const playerPane = ref<{ getPlayer: () => RoomPlayerApi | null } | null>(null);
    const getPlayer = () => playerPane.value?.getPlayer() ?? null;

    // Template refs of the shell: the header toggle, the layout box, and the
    // sidebar panel with the sheet body inside it.
    const headerRef = ref<{ focusToggle: () => void } | null>(null);
    const layoutRef = ref<HTMLElement | null>(null);
    const devicePrefs = useDevicePrefsStore();
    const panelRef = ref<HTMLElement | null>(null);
    const sheetBodyRef = ref<HTMLElement | null>(null);
    const {
        sidebarCollapsed,
        panelOpen,
        sheetMode,
        mobilePanelOpen,
        sheet,
        onToggleClick,
        panelTab,
        settingsOpen,
    } = useRoomShell({ headerRef, layoutRef, panelRef, sheetBodyRef });

    providePlaybackRights(canMutate);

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
        getPlayer,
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
        getPlayer,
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
        getPlayer,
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

    // Playback, seek-preview, advance and item write-back senders live in useRoomPlayback.
    const send = useRoomPlayback({
        socket,
        getRoomId: () => roomId.value,
        canSend: () => canMutate.value,
        isConnected: () => connected.value,
        isSnapshotSeen: () => snapshotSeen.value,
        getCurrentItem: () => currentItem.value,
    });
    providePlaybackRateSender(send.sendRate);
    // SponsorBlock toasts: Skipping/Skipped with owner and co-host actions.
    useSponsorBlockToasts({
        sponsor,
        canControl: () => canMutate.value,
        send: send.sendSponsorCommand,
    });

    // The buffering wait is a toast, not a player overlay: one in-progress
    // toast per wait, with the owner's release as its action.
    useBufferingWaitToast({
        playback: () => playback.value,
        presence: () => presenceUsers.value,
        selfUserId: () => selfUid.value,
        canRelease: () => role.value === 'owner',
        onRelease: () => send.sendPlayback('playback:play'),
    });

    // The connection's S2C handlers: the feed's frames plus the join gate and
    // the delete dialog's close on a remote delete.
    connection.bind({
        feed: {
            onSnapshot,
            onControl,
            onPresence,
            onClock: onClockFeed,
            onCapabilities: onCapabilitiesFeed,
        },
        join: { onJoinRejected, onSnapshotSeen: onJoinSnapshotSeen },
        confirmDelete,
    });

    function onPlayerReady(): void {
        feedOnPlayerReady();
        applyPrefsToPlayer();
    }

    defineExpose({ handleRoomDeleted: connection.handleRoomDeleted });
</script>

<template>
    <div class="room-page">
        <local-file-picker />
        <room-header
            v-if="room"
            ref="headerRef"
            class="-mx-3 -mt-3 shrink-0 sm:-mx-4 sm:-mt-4"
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
                    <room-player-area
                        ref="playerPane"
                        :inert="mobilePanelOpen"
                        :current-src="currentSrc"
                        :src="playerSrc"
                        :use-hls="isHls"
                        :item="currentItem"
                        :name="currentName"
                        :sponsor-marks="sponsorMarks"
                        :playback-rate="roomRate"
                        :room-id="roomId"
                        :youtube-iframe="youtubeIframe"
                        :remote-seeker="seekPreviewText"
                        :remote-pointers="remotePointers"
                        :advance-on-ended="advanceOnEndedId"
                        :streams="streams"
                        :captions="captions"
                        :stream-id="preferredStreamId"
                        :caption="preferredCaption"
                        :needs-password="needsPassword"
                        :password-invalid="passwordInvalid"
                        @submit="onPasswordSubmit"
                        @ready="onPlayerReady"
                        @stream-change="chooseStream"
                        @local-play="send.sendPlayback('playback:play')"
                        @local-pause="send.sendPlayback('playback:pause')"
                        @local-seek="send.sendPlayback('playback:seek', Math.round($event * 1000))"
                        @local-seek-progress="
                            send.sendPlayback('playback:seek', Math.round($event * 1000), true)
                        "
                        @local-ended="send.sendAdvanceEnded"
                        @presence-change="reporter.reportNow()"
                        @seek-preview="send.sendSeekPreview"
                        @cursor-point="send.sendCursorPoint"
                        @item-error="send.sendItemError"
                        @item-duration="send.sendItemDuration"
                        @item-title="send.sendItemTitle"
                    />
                    <room-sidebar-resizer v-if="!sidebarCollapsed" />
                    <aside
                        ref="panelRef"
                        class="room-sidebar"
                        :class="{ 'room-sidebar-collapsed': sidebarCollapsed }"
                        :style="{ '--room-sidebar-width': `${devicePrefs.sidebarWidth}px` }"
                        tabindex="-1"
                        :inert="sidebarCollapsed"
                    >
                        <!-- Bottom sheet only: the grab handle and the title row drag it. -->
                        <room-sheet-handle :grab="sheet.grab" />
                        <room-sidebar-head
                            :panel-tab="panelTab"
                            :show-watchers="sheetMode"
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
                            <room-sidebar-body
                                :panel-tab="panelTab"
                                :sheet-mode="sheetMode"
                                :can-mutate="canMutate"
                                :items="panelItems"
                                :playlist="playlist"
                                :share="localShare"
                                :users="presenceUsers"
                                :viewer-role="role"
                                :moderation="moderation"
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
                    data-testid="room-strip-close"
                    @click="sidebarCollapsed = true"
                />
            </div>
            <room-settings-dialog
                v-if="canSettings"
                :controller="security"
                :is-owner="isOwner"
                :is-site-admin="session.role === 'admin'"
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
            <app-footer room class="room-footer">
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
            </app-footer>
        </template>
        <session-load-error v-else-if="sessionFailed" @retry="retrySession" />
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

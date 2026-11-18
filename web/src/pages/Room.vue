// Room page (PLAN §2.1/§2.10): WS player, playlist/logs panel, users strip, owner/admin delete.
<script setup lang="ts">
  import { computed, onBeforeUnmount, onMounted, ref } from 'vue'
  import { useRoute, useRouter } from 'vue-router'
  import type { RoomDetail } from '../api'
  import type { RoomRole } from '../api/ws-types'
  import DeleteRoomDialog from '../components/DeleteRoomDialog.vue'
  import JoinPasswordPrompt from '../components/JoinPasswordPrompt.vue'
  import PlaylistPanel from '../components/PlaylistPanel.vue'
  import RoomActionLog from '../components/RoomActionLog.vue'
  import RoomHeader from '../components/RoomHeader.vue'
  import type { RoomPlayerApi } from '../components/RoomPlayer.vue'
  import RoomPlayer from '../components/RoomPlayer.vue'
  import RoomPresence from '../components/RoomPresence.vue'
  import RoomSettingsDialog from '../components/RoomSettingsDialog.vue'
  import RoomSidebarRail from '../components/RoomSidebarRail.vue'
  import { useJoinPassword } from '../composables/useJoinPassword'
  import { useLocalShare } from '../composables/useLocalShare'
  import {
    type PlaylistSnapshotItem,
    parseRoomErrorText,
    unwrapPayload,
    usePlaylist,
  } from '../composables/usePlaylist'
  import { usePresenceReporter } from '../composables/usePresenceReporter'
  import { useRoomDelete } from '../composables/useRoomDelete'
  import { useRoomFeed } from '../composables/useRoomFeed'
  import { useRoomSecurity } from '../composables/useRoomSecurity'
  import { useSession } from '../composables/useSession'
  import { useSidebarCollapsed } from '../composables/useSidebarCollapsed'
  import { useViewerMediaPreferences } from '../composables/useViewerMediaPreferences'
  import { observeServerNowMs } from '../player/server-clock'
  import { toRoomRole } from '../player/sync'
  import { ensureAnonymousIdentity, RoomSocket, type WireMessage } from '../realtime/ws'
  import { logSeekPreview } from '../telemetry/events'

  const route = useRoute()
  const router = useRouter()
  const { session, fetchMe } = useSession()
  const socket = new RoomSocket()
  const playlist = usePlaylist(socket, () => roomId.value)
  const localShare = useLocalShare(socket, () => roomId.value)
  const security = useRoomSecurity(socket, () => roomId.value)

  const room = ref<RoomDetail | null>(null)
  const error = ref('')
  const wsError = ref('')
  const notice = ref('')
  const connected = ref(false)
  const creationPending = ref(false)
  const role = ref<RoomRole | null>(null)
  const selfUid = ref<string | null>(null)
  const playerRef = ref<RoomPlayerApi | null>(null)
  const { sidebarCollapsed, panelOpen, toggleSidebar, expandSidebar } = useSidebarCollapsed()
  const panelTab = ref<'playlist' | 'logs'>('playlist')
  const settingsOpen = ref(false)
  const snapshotSeen = ref(false)

  const roomId = computed(() =>
    Array.isArray(route.params.id) ? (route.params.id[0] ?? '') : (route.params.id ?? ''),
  )

  const isOwner = computed(() => role.value === 'owner')
  // Site admins may open room settings (only the YouTube setting is theirs).
  const canSettings = computed(
    () => room.value !== null && (isOwner.value || session.value.role === 'admin'),
  )
  const canDelete = computed(
    () => room.value !== null && (isOwner.value || session.value.role === 'admin'),
  )

  const canMutate = computed(() => role.value === 'owner' || role.value === 'moderator')

  function railTab(tab: 'playlist' | 'logs'): void {
    panelTab.value = tab
    expandSidebar()
  }

  function onRoomError(message: WireMessage): void {
    const detail = message.message
    const legacy = typeof detail === 'string' && detail !== '' ? detail : null
    wsError.value = parseRoomErrorText(message) ?? legacy ?? 'Room error.'
  }

  const {
    needsPassword,
    passwordInvalid,
    onJoinRejected,
    onPasswordSubmit,
    onSnapshotSeen: onJoinSnapshotSeen,
  } = useJoinPassword(
    socket,
    (text) => {
      wsError.value = text
    },
    onRoomError,
  )
  const { confirmDelete, deleteBusy, deleteError, openDeleteDialog, onConfirmDelete } =
    useRoomDelete(() => room.value, router)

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
        mimeType: null,
      })),
    () => roomId.value,
  )

  const {
    panelItems,
    currentIndex,
    currentItem,
    currentName,
    currentSrc,
    isHls,
    roomRate,
    youtubeIframe,
    presenceUsers,
    seekPreviewText,
    onSnapshot,
    onCapabilities: onCapabilitiesFeed,
    onControl,
    onPresence,
    onPlayerReady: feedOnPlayerReady,
  } = feed
  const reporter = usePresenceReporter({
    socket,
    getRoomId: () => roomId.value,
    getPlayer: () => playerRef.value,
    isJoined: () => connected.value && snapshotSeen.value,
    canSend: () => canMutate.value,
  })
  const {
    streams,
    captions,
    streamId: preferredStreamId,
    captionId: preferredCaptionId,
    preferredSrc,
    chooseStream,
    chooseCaption,
    onPlayerReady: applyPrefsToPlayer,
  } = useViewerMediaPreferences({
    socket,
    getRoomId: () => roomId.value,
    getItemId: () => currentItem.value?.id ?? null,
    getSelfUid: () => selfUid.value,
    getPlayer: () => playerRef.value,
    canSend: () => canMutate.value,
  })
  const playerSrc = computed(() => preferredSrc.value ?? currentSrc.value)

  function handleSnapshot(message: WireMessage): void {
    onJoinSnapshotSeen()
    snapshotSeen.value = true
    wsError.value = ''
    const createdId = onSnapshot(message)
    if (createdId !== null && room.value !== null && room.value.id !== createdId) {
      room.value = { ...room.value, id: createdId, slug: createdId }
    }
    if (creationPending.value && createdId !== null) {
      creationPending.value = false
      void router.replace({ name: 'room', params: { id: createdId } })
    }
  }

  function onCapabilities(message: WireMessage): void {
    const frame = unwrapPayload(message)
    const parsed = toRoomRole(frame)
    if (parsed) {
      role.value = parsed
    } else if (frame.canMutate === true) {
      role.value = 'moderator'
    } else if (frame.canMutate === false) {
      role.value = 'guest'
    }
    if (room.value) {
      room.value.isOwner = role.value === 'owner'
    }
    // Keep the viewer capability (viewerToken + uid) for local-file
    // playback; covers the join mint and viewer:remint rotations.
    onCapabilitiesFeed(message)
  }

  function onClock(message: WireMessage): void {
    const stamp = message.serverNowMs
    if (typeof stamp === 'number') {
      observeServerNowMs(stamp)
    }
  }

  function sendPlayback(
    type: 'playback:play' | 'playback:pause' | 'playback:seek',
    positionMs?: number,
  ): void {
    if (!canMutate.value) {
      return
    }
    const field = type === 'playback:seek' ? 'targetMs' : 'currentTimeMs'
    socket.send({
      type,
      roomId: roomId.value,
      ...(positionMs !== undefined ? { [field]: positionMs } : {}),
    })
  }

  function sendSeekPreview(active: boolean, targetMs: number | null): void {
    if (!canMutate.value || !connected.value || !snapshotSeen.value) {
      return
    }
    logSeekPreview(active, targetMs)
    socket.send({
      type: 'seek:preview',
      roomId: roomId.value,
      active,
      ...(active && targetMs !== null ? { targetMs } : {}),
    })
  }

  function onPlayerReady(): void {
    feedOnPlayerReady()
    applyPrefsToPlayer()
  }

  async function handleRoomDeleted(): Promise<void> {
    confirmDelete.value = false
    notice.value = 'This room was deleted.'
    await router.push('/')
  }

  onMounted(() => {
    socket.onStatusChange = (status) => {
      connected.value = status === 'open'
    }
    socket.on('room:snapshot', handleSnapshot)
    socket.on('room:control', onControl)
    socket.on('presence:batch', onPresence)
    socket.on('session:capabilities', onCapabilities)
    socket.on('session:clock', onClock)
    socket.on('room:deleted', () => void handleRoomDeleted())
    socket.on('room:error', onRoomError)
    socket.on('room:join:rejected', onJoinRejected)
    void (async () => {
      const me = await fetchMe()
      error.value = ''
      const id = roomId.value === 'new' && route.query.create === 'random' ? '' : roomId.value
      room.value = { id, slug: id, isOwner: false, itemCount: 0, items: [] }
      creationPending.value = roomId.value === 'new' && route.query.create === 'random'
      const target = creationPending.value ? '' : roomId.value
      if (me.userId === null) {
        const identity = ensureAnonymousIdentity()
        selfUid.value = identity.uid
        socket.connect({
          roomId: target,
          userId: identity.uid,
          userSecret: identity.secret,
          sessionKind: 'room',
        })
      } else {
        selfUid.value = me.userId
        socket.connect({ roomId: target, sessionKind: 'room' })
      }
    })()
  })

  onBeforeUnmount(() => socket.close())

  defineExpose({ handleRoomDeleted })
</script>

<template>
  <div class="flex h-dvh min-h-0 w-full flex-col gap-3 p-3 sm:p-4">
    <room-header
      v-if="room"
      class="shrink-0"
      :slug="room.slug"
      :room-id="roomId"
      :can-delete="canDelete"
      :can-mutate="canMutate"
      :can-settings="canSettings"
      :panel-open="panelOpen"
      :panel-tab="panelTab"
      @delete-click="openDeleteDialog"
      @settings-click="settingsOpen = true"
      @toggle-panel="toggleSidebar"
      @update:tab="panelTab = $event"
    />
    <div class="shrink-0 space-y-1">
      <p v-if="error !== ''" class="text-sm text-destructive">{{ error }}</p>
      <join-password-prompt
        v-if="needsPassword"
        :invalid="passwordInvalid"
        @submit="onPasswordSubmit"
      />
      <p v-else-if="wsError !== ''" class="text-sm text-destructive">{{ wsError }}</p>
      <p v-if="notice !== ''" class="text-sm text-amber-300">{{ notice }}</p>
      <p v-if="!connected && error === ''" class="text-sm text-muted-foreground">
        Connecting to room…
      </p>
    </div>
    <template v-if="room">
      <div
        class="grid min-h-0 flex-1 grid-cols-1 grid-rows-[minmax(0,1fr)_auto] gap-3 lg:grid-cols-[minmax(0,1fr)_auto] lg:grid-rows-[minmax(0,1fr)]"
      >
        <div class="flex min-h-0 min-w-0 flex-col gap-2">
          <section
            class="flex min-h-0 w-full flex-1 items-center justify-center overflow-hidden rounded-xl border border-border bg-black"
            aria-label="player"
          >
            <room-player
              v-if="currentSrc !== ''"
              ref="playerRef"
              class="h-full min-h-0 w-full"
              :src="playerSrc"
              :use-hls="isHls"
              :mime-type="currentItem?.mimeType ?? null"
              :playback-rate="roomRate"
              :youtube-iframe="youtubeIframe"
              :source-url="currentItem?.sourceUrl ?? ''"
              :remote-seeker="seekPreviewText"
              :streams="streams"
              :captions="captions"
              :stream-id="preferredStreamId"
              :caption-id="preferredCaptionId"
              @ready="onPlayerReady"
              @stream-change="chooseStream"
              @caption-change="chooseCaption"
              @local-play="sendPlayback('playback:play')"
              @local-pause="sendPlayback('playback:pause')"
              @local-seek="sendPlayback('playback:seek', Math.round($event * 1000))"
              @presence-change="reporter.reportNow()"
              @seek-preview="sendSeekPreview"
            />
            <div
              v-else
              class="flex h-full w-full items-center justify-center px-4 text-center text-sm text-muted-foreground"
            >
              {{ currentName }}
            </div>
          </section>
          <p v-if="!canMutate" class="shrink-0 text-xs text-muted-foreground">
            Guests watch along; only owners and moderators control playback.
          </p>
        </div>
        <aside
          class="flex max-h-72 min-h-0 w-full flex-col overflow-hidden rounded-xl border border-border bg-card transition-[width] duration-200 motion-reduce:transition-none lg:max-h-none"
          :class="sidebarCollapsed ? 'lg:w-12' : 'lg:w-[22rem]'"
        >
          <room-sidebar-rail
            v-if="sidebarCollapsed"
            :panel-tab="panelTab"
            @expand="toggleSidebar"
            @select-tab="railTab"
          />
          <div v-else class="min-h-0 flex-1 overflow-y-auto p-3">
            <playlist-panel
              v-if="panelTab === 'playlist'"
              :items="panelItems"
              :can-mutate="canMutate"
              :current-index="currentIndex"
              :controller="playlist"
              :share="localShare"
            />
            <room-action-log v-else :socket="socket" :default-open="true" />
          </div>
        </aside>
      </div>
      <room-presence class="max-h-36 shrink-0 overflow-y-auto sm:max-h-44" :users="presenceUsers" />
      <room-settings-dialog
        v-if="canSettings"
        :controller="security"
        :is-owner="isOwner"
        :open="settingsOpen"
        @close="settingsOpen = false"
      />
      <delete-room-dialog
        v-if="confirmDelete"
        :slug="room.slug"
        :busy="deleteBusy"
        :server-error="deleteError"
        @close="confirmDelete = false"
        @confirm="onConfirmDelete"
      />
      <footer
        class="flex shrink-0 flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground"
      >
        <p>&copy; 2026 bakasync</p>
        <nav class="flex items-center gap-3" aria-label="legal">
          <router-link to="/imprint" class="hover:text-foreground">Imprint</router-link>
          <router-link to="/privacy" class="hover:text-foreground">Privacy</router-link>
          <router-link to="/terms" class="hover:text-foreground">Terms</router-link>
        </nav>
      </footer>
    </template>
    <p v-else class="text-sm text-muted-foreground">Loading room…</p>
  </div>
</template>

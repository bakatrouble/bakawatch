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
  import ViewerMediaPreferences from '../components/ViewerMediaPreferences.vue'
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
  import { useViewerMediaPreferences } from '../composables/useViewerMediaPreferences'
  import { observeServerNowMs } from '../player/server-clock'
  import { toRoomRole } from '../player/sync'
  import { ensureAnonymousIdentity, RoomSocket, type WireMessage } from '../realtime/ws'

  const route = useRoute()
  const router = useRouter()
  const { session, fetchMe } = useSession()
  const socket = new RoomSocket()
  // Playlist WS controller (PLAN §2.9): preview/import results and the
  // playlist:* sends. Subscriptions register on the W03 client here.
  const playlist = usePlaylist(socket, () => roomId.value)
  // Local-file share provider (G08): answers local-media:read on the
  // same page socket; the panel mounts the share button when set.
  const localShare = useLocalShare(socket, () => roomId.value)
  // Owner security controller (PLAN §2.4): subscribes to room:snapshot and
  // room:admission:changed on the page socket; RoomSettings renders it.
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
  // Reference layout: side-panel visibility/tab + settings dialog.
  const panelOpen = ref(true)
  const panelTab = ref<'playlist' | 'logs'>('playlist')
  const settingsOpen = ref(false)
  // Set on the first snapshot; reporter/seek sends stay silent before that.
  const snapshotSeen = ref(false)

  const roomId = computed(() =>
    Array.isArray(route.params.id) ? (route.params.id[0] ?? '') : (route.params.id ?? ''),
  )

  const isOwner = computed(() => role.value === 'owner')
  const canDelete = computed(
    () => room.value !== null && (isOwner.value || session.value.role === 'admin'),
  )

  const canMutate = computed(() => role.value === 'owner' || role.value === 'moderator')

  function onRoomError(message: WireMessage): void {
    const detail = message.message
    const legacy = typeof detail === 'string' && detail !== '' ? detail : null
    wsError.value = parseRoomErrorText(message) ?? legacy ?? 'Room error.'
  }

  // Join-password gate (PLAN §2.4, G10) + creation rejects (PLAN §2.8).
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

  // Live feed via the room store.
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
    presenceUsers,
    seekPreviewText,
    onSnapshot,
    onControl,
    onPresence,
    onPlayerReady: feedOnPlayerReady,
  } = feed

  // Presence heartbeat (SYNC-94): poll + event nudges, joined-only.
  const reporter = usePresenceReporter({
    socket,
    getRoomId: () => roomId.value,
    getPlayer: () => playerRef.value,
    isJoined: () => connected.value && snapshotSeen.value,
    canSend: () => canMutate.value,
  })
  // Per-viewer stream/caption choices (SYNC-96): snapshot-backed, joined-only.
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
  // A picked non-default stream plays through the same src binding.
  const playerSrc = computed(() => preferredSrc.value ?? currentSrc.value)

  // Snapshot wrapper: adopt the server slug, then follow a random create
  // with a replace to the real room URL.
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

  // session:capabilities nests role/canMutate inside `payload` on the wire.
  // A bare canMutate without a role string grants moderator (both mutate).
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

  // Live seek indicator (SYNC-95): active sends come throttled from the player.
  function sendSeekPreview(active: boolean, targetMs: number | null): void {
    if (!canMutate.value || !connected.value || !snapshotSeen.value) {
      return
    }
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

  // S2C room:deleted: the room was deleted elsewhere; show a notice and leave.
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
    socket.on('room:deleted', () => {
      void handleRoomDeleted()
    })
    socket.on('room:error', onRoomError)
    socket.on('room:join:rejected', onJoinRejected)
    void (async () => {
      const me = await fetchMe()
      // No GET room endpoint (PLAN §2.2): the shell comes from the route
      // and the WS snapshot adopts the real slug (random creates included).
      error.value = ''
      const id = roomId.value === 'new' && route.query.create === 'random' ? '' : roomId.value
      room.value = { id, slug: id, isOwner: false, itemCount: 0, items: [] }
      // Random create (PLAN §2.8): join with no roomId; the first snapshot navigates to it.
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

  onBeforeUnmount(() => {
    socket.close()
  })

  // Exposed so a test can invoke the S2C handler.
  defineExpose({ handleRoomDeleted })
</script>

<template>
  <div class="mx-auto flex min-h-full w-full max-w-6xl flex-col gap-3 p-3 sm:p-4">
    <room-header
      v-if="room"
      :slug="room.slug"
      :room-id="roomId"
      :can-delete="canDelete"
      :can-mutate="canMutate"
      :can-settings="role === 'owner'"
      :panel-open="panelOpen"
      :panel-tab="panelTab"
      @delete-click="openDeleteDialog"
      @settings-click="settingsOpen = true"
      @toggle-panel="panelOpen = !panelOpen"
      @update:tab="panelTab = $event"
    />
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
    <template v-if="room">
      <div class="grid items-start gap-3 lg:grid-cols-[minmax(0,1fr)_21rem]">
        <div class="min-w-0">
          <section
            class="overflow-hidden rounded-xl border border-border bg-black"
            aria-label="player"
          >
            <room-player
              v-if="currentSrc !== ''"
              ref="playerRef"
              :src="playerSrc"
              :use-hls="isHls"
              :playback-rate="roomRate"
              :remote-seeker="seekPreviewText"
              @ready="onPlayerReady"
              @local-play="sendPlayback('playback:play')"
              @local-pause="sendPlayback('playback:pause')"
              @local-seek="sendPlayback('playback:seek', Math.round($event * 1000))"
              @presence-change="reporter.reportNow()"
              @seek-preview="sendSeekPreview"
            />
            <div
              v-else
              class="flex aspect-video items-center justify-center px-4 text-center text-sm text-muted-foreground"
            >
              {{ currentName }}
            </div>
          </section>
          <viewer-media-preferences
            :streams="streams"
            :captions="captions"
            :stream-id="preferredStreamId"
            :caption-id="preferredCaptionId"
            @stream-change="chooseStream"
            @caption-change="chooseCaption"
          />
          <p v-if="!canMutate" class="mt-2 text-xs text-muted-foreground">
            Guests watch along; only owners and moderators control playback.
          </p>
        </div>
        <aside
          v-if="panelOpen"
          class="min-h-0 rounded-xl border border-border bg-card p-3 lg:sticky lg:top-3 lg:max-h-[calc(100vh-6rem)] lg:overflow-y-auto"
        >
          <playlist-panel
            v-if="panelTab === 'playlist'"
            :items="panelItems"
            :can-mutate="canMutate"
            :current-index="currentIndex"
            :controller="playlist"
            :share="localShare"
          />
          <room-action-log v-else :socket="socket" :default-open="true" />
        </aside>
      </div>
      <room-presence :users="presenceUsers" />
      <room-settings-dialog
        v-if="role === 'owner'"
        :controller="security"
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
        class="flex flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground"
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

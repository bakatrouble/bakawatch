// Playlist WS controller (PLAN §2.3, §2.9): the preview/import round-trips
// plus the playlist:* mutation senders, over the W03 RoomSocket. The room
// page owns one instance and passes it to PlaylistPanel (which forwards it
// to ImportPlaylistDialog); both components stay presentational. Every
// inbound type is routed through the W03 client subscription here.
import { onUnmounted, ref } from 'vue'
import type { RoomSocket, WireMessage } from '../realtime/ws'

export interface PlaylistPreviewEntry {
  entryId: string
  index: number
  title: string
  durationSeconds: number | null
  isLive: boolean
  duplicate: boolean
  unavailable: string | null
}

export interface PlaylistPreviewState {
  previewId: string
  entries: PlaylistPreviewEntry[]
  truncated: boolean
  totalCount: number | null
}

export interface PlaylistImportIssue {
  entryId: string
  reason: string
}

export interface PlaylistImportResult {
  added: string[]
  skipped: PlaylistImportIssue[]
  failed: PlaylistImportIssue[]
}

// One playlist row as seen in room:snapshot: the core camelCase fields plus
// the flattened extras (ingestError, isLive) the server keeps in `extra`.
export interface PlaylistSnapshotItem {
  id: string
  name: string
  ingestStatus: string
  ingestError: string | null
  isLive: boolean
  sourceUrl: string
  playableUrl: string
  // Local-file MIME from the server's flattened `localMimeType` extra
  // (extensionless range-route URLs need it for the player source type).
  mimeType: string | null
}

function asRecord(value: unknown): Record<string, unknown> | null {
  return typeof value === 'object' && value !== null ? (value as Record<string, unknown>) : null
}

function asString(value: unknown): string | null {
  return typeof value === 'string' ? value : null
}

function asFiniteNumber(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null
}

// The inline `payload` object the server nests S2C fields under; null when
// the frame carries fields top-level (forward-compatible either way).
export function messagePayload(message: WireMessage): Record<string, unknown> | null {
  return asRecord((message as Record<string, unknown>).payload)
}

// Merge the nested payload over the top-level frame so the defensive
// readers below and in the room page accept both shapes.
export function unwrapPayload(message: WireMessage): WireMessage {
  const payload = messagePayload(message)
  return payload ? { ...message, ...payload } : message
}

function parsePreviewEntry(raw: unknown, fallbackIndex: number): PlaylistPreviewEntry | null {
  const record = asRecord(raw)
  if (!record) {
    return null
  }
  const entryId = asString(record.entryId)
  const title = asString(record.title)
  if (!entryId || !title) {
    return null
  }
  const index = asFiniteNumber(record.index)
  return {
    entryId,
    index: index === null ? fallbackIndex : Math.floor(index),
    title,
    durationSeconds: asFiniteNumber(record.durationSeconds),
    isLive: record.isLive === true,
    duplicate: record.duplicate === true,
    unavailable: asString(record.unavailable),
  }
}

// playlist:preview:result {previewId, entries[], truncated} (PLAN §2.9).
// The server sends no totalCount; the mock shape may carry one.
export function parsePlaylistPreview(message: WireMessage): PlaylistPreviewState | null {
  const frame = unwrapPayload(message)
  if (frame.type !== 'playlist:preview:result') {
    return null
  }
  const previewId = asString(frame.previewId)
  const rawEntries = Array.isArray(frame.entries) ? frame.entries : null
  if (!previewId || !rawEntries) {
    return null
  }
  const entries: PlaylistPreviewEntry[] = []
  rawEntries.forEach((raw, position) => {
    const entry = parsePreviewEntry(raw, position)
    if (entry) {
      entries.push(entry)
    }
  })
  return {
    previewId,
    entries,
    truncated: frame.truncated === true,
    totalCount: asFiniteNumber(frame.totalCount),
  }
}

function parseIssue(raw: unknown): PlaylistImportIssue | null {
  const record = asRecord(raw)
  if (!record) {
    return null
  }
  const entryId = asString(record.entryId)
  const reason = asString(record.reason)
  return entryId && reason ? { entryId, reason } : null
}

// playlist:import:result {added[], skipped[], failed[]} (PLAN §2.9). The
// server sends added as [{entryId, itemId}]; normalize to entry ids.
export function parsePlaylistImportResult(message: WireMessage): PlaylistImportResult | null {
  const frame = unwrapPayload(message)
  if (frame.type !== 'playlist:import:result') {
    return null
  }
  if (
    !Array.isArray(frame.added) ||
    !Array.isArray(frame.skipped) ||
    !Array.isArray(frame.failed)
  ) {
    return null
  }
  const added: string[] = []
  for (const raw of frame.added) {
    if (typeof raw === 'string') {
      added.push(raw)
      continue
    }
    const record = asRecord(raw)
    const entryId = record ? asString(record.entryId) : null
    if (entryId) {
      added.push(entryId)
    }
  }
  const skipped: PlaylistImportIssue[] = []
  for (const raw of frame.skipped) {
    const issue = parseIssue(raw)
    if (issue) {
      skipped.push(issue)
    }
  }
  const failed: PlaylistImportIssue[] = []
  for (const raw of frame.failed) {
    const issue = parseIssue(raw)
    if (issue) {
      failed.push(issue)
    }
  }
  return { added, skipped, failed }
}

// One snapshot playlist row, tolerant of missing extras.
export function parseSnapshotItem(raw: unknown): PlaylistSnapshotItem | null {
  const record = asRecord(raw)
  if (!record) {
    return null
  }
  const id = asString(record.id)
  const name = asString(record.name)
  if (!id || !name) {
    return null
  }
  return {
    id,
    name,
    ingestStatus: asString(record.ingestStatus) ?? '',
    ingestError: asString(record.ingestError),
    isLive: record.isLive === true,
    sourceUrl: asString(record.sourceUrl) ?? '',
    playableUrl: asString(record.playableUrl) ?? '',
    mimeType: asString(record.localMimeType),
  }
}

// room:error carries {code, reason?} inside payload (PLAN §2.3).
export function parseRoomErrorText(message: WireMessage): string | null {
  const frame = unwrapPayload(message)
  if (frame.type !== 'room:error') {
    return null
  }
  const code = asString(frame.code) ?? 'room-error'
  const reason = asString(frame.reason) ?? asString(frame.message) ?? ''
  return reason === '' ? code : `${code}: ${reason}`
}

// Snapshot playlist rows, dropping malformed entries.
export function parseSnapshotItems(frame: WireMessage): PlaylistSnapshotItem[] {
  if (!Array.isArray(frame.playlist)) {
    return []
  }
  const items: PlaylistSnapshotItem[] = []
  for (const raw of frame.playlist) {
    const parsed = parseSnapshotItem(raw)
    if (parsed) {
      items.push(parsed)
    }
  }
  return items
}

// Display names keyed by user id from a snapshot frame: the server sends an
// id-keyed map, the generated contract an array; accept both.
export function snapshotDisplayNames(frame: WireMessage): Map<string, string> {
  const names = new Map<string, string>()
  const raw = frame.participants
  if (Array.isArray(raw)) {
    for (const participant of raw) {
      const record = asRecord(participant)
      const userId = record ? asString(record.userId) : null
      const username = record ? asString(record.username) : null
      if (userId && username) {
        names.set(userId, username)
      }
    }
    return names
  }
  const map = asRecord(raw)
  if (map) {
    for (const [userId, entry] of Object.entries(map)) {
      const username = asRecord(entry)?.username
      if (typeof username === 'string' && username !== '') {
        names.set(userId, username)
      }
    }
  }
  return names
}

export function usePlaylist(socket: RoomSocket, getRoomId: () => string) {
  const preview = ref<PlaylistPreviewState | null>(null)
  const previewPending = ref(false)
  const previewError = ref('')
  const importResult = ref<PlaylistImportResult | null>(null)
  const importPending = ref(false)
  const importError = ref('')

  function send(type: string, fields: Record<string, unknown>): boolean {
    return socket.send({ type, roomId: getRoomId(), ...fields })
  }

  function onPreviewResult(message: WireMessage): void {
    const parsed = parsePlaylistPreview(message)
    if (!parsed) {
      return
    }
    preview.value = parsed
    previewError.value = ''
    previewPending.value = false
    importResult.value = null
    importError.value = ''
  }

  function onImportResult(message: WireMessage): void {
    const parsed = parsePlaylistImportResult(message)
    if (!parsed) {
      return
    }
    importResult.value = parsed
    importError.value = ''
    importPending.value = false
  }

  // Attribute a room:error to the in-flight preview/import round-trip, if
  // any. Unrelated errors still reach the room page's own subscription.
  function onRoomError(message: WireMessage): void {
    if (!previewPending.value && !importPending.value) {
      return
    }
    const text = parseRoomErrorText(message) ?? 'room-error'
    if (previewPending.value) {
      previewError.value = text
      previewPending.value = false
    }
    if (importPending.value) {
      importError.value = text
      importPending.value = false
    }
  }

  const offPreview = socket.on('playlist:preview:result', onPreviewResult)
  const offImport = socket.on('playlist:import:result', onImportResult)
  const offError = socket.on('room:error', onRoomError)

  function dispose(): void {
    offPreview()
    offImport()
    offError()
  }

  onUnmounted(dispose)

  // playlist:preview {url} (PLAN §2.9 step 2).
  function requestPreview(url: string): boolean {
    if (url.trim() === '') {
      return false
    }
    previewError.value = ''
    importResult.value = null
    importError.value = ''
    previewPending.value = true
    if (!send('playlist:preview', { url: url.trim() })) {
      previewPending.value = false
      previewError.value = 'Not connected.'
      return false
    }
    return true
  }

  // playlist:import {previewId, entryIds[]} (PLAN §2.9 step 5).
  function confirmImport(previewId: string, entryIds: string[]): boolean {
    if (previewId === '' || entryIds.length === 0) {
      return false
    }
    importError.value = ''
    importPending.value = true
    if (!send('playlist:import', { previewId, entryIds })) {
      importPending.value = false
      importError.value = 'Not connected.'
      return false
    }
    return true
  }

  // playlist:add:url {url, name?} — single-URL add, owner/moderator only.
  function addUrl(url: string): boolean {
    return url.trim() === '' ? false : send('playlist:add:url', { url: url.trim() })
  }

  // playlist:select {index}.
  function selectIndex(index: number): boolean {
    return Number.isInteger(index) && index >= 0 ? send('playlist:select', { index }) : false
  }

  // playlist:reorder {from, to} — up/down buttons, no drag and drop.
  function moveItem(from: number, to: number): boolean {
    if (!Number.isInteger(from) || !Number.isInteger(to) || from < 0 || to < 0 || from === to) {
      return false
    }
    return send('playlist:reorder', { from, to })
  }

  // playlist:rename {itemId, name}.
  function renameItem(itemId: string, name: string): boolean {
    return itemId === '' || name.trim() === '' ? false : send('playlist:rename', { itemId, name })
  }

  // playlist:remove {itemId}.
  function removeItem(itemId: string): boolean {
    return itemId === '' ? false : send('playlist:remove', { itemId })
  }

  // playlist:retry {itemId} — back to resolving so the resolver runs again.
  function retryItem(itemId: string): boolean {
    return itemId === '' ? false : send('playlist:retry', { itemId })
  }

  return {
    preview,
    previewPending,
    previewError,
    importResult,
    importPending,
    importError,
    requestPreview,
    confirmImport,
    addUrl,
    selectIndex,
    moveItem,
    renameItem,
    removeItem,
    retryItem,
    dispose,
  }
}

export type PlaylistController = ReturnType<typeof usePlaylist>

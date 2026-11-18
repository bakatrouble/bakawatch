// Action-log controller (PLAN §2.3, §2.4): reads `actionLog` from
// room:snapshot (payload-first, as usePlaylist does) and filters it by
// category, actor, free text, and time preset. All filter logic is pure
// functions so it stays unit-free; rendering lives in LogPanel.
import { computed, onUnmounted, ref } from 'vue'
import type { RoomSocket, WireMessage } from '../realtime/ws'
import { unwrapPayload } from './usePlaylist'

export interface ActionLogEntry {
  id: string
  at: number
  roomId: string
  actorUserId: string | null
  actorUsername: string | null
  action: string
  payload: unknown
  error: string | null
}

export type ActionCategory =
  | 'playback'
  | 'playlist'
  | 'participant'
  | 'room'
  | 'local-media'
  | 'other'

export const ACTION_CATEGORIES: ActionCategory[] = [
  'playback',
  'playlist',
  'participant',
  'room',
  'local-media',
  'other',
]

export type TimePreset = 'all' | 'last-5m' | 'last-hour'

export const TIME_PRESETS: TimePreset[] = ['all', 'last-5m', 'last-hour']

export interface ActionLogFilters {
  category: 'all' | ActionCategory
  actor: string
  search: string
  timePreset: TimePreset
}

export interface ActorOption {
  value: string
  label: string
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

// Category from the action prefix (before the first `:` or `.`):
// `playback:pause` -> playback, `playlist.add` -> playlist,
// `local-media:ready` -> local-media. Anything outside the five known
// buckets (for example `ownership.transferred`) falls into `other`.
export function categoryOf(action: string): ActionCategory {
  const prefix = action.split(/[:.]/, 2)[0] ?? ''
  switch (prefix) {
    case 'playback':
    case 'playlist':
    case 'participant':
    case 'room':
    case 'local-media':
      return prefix
    default:
      return 'other'
  }
}

// One snapshot actionLog row, tolerant of missing optionals. The server
// (actionlog.rs) sends no id, so the client synthesizes one from the
// room, timestamp, and position in the received (newest-first) order.
export function parseActionLogEntry(
  raw: unknown,
  roomIdFallback: string,
  index: number,
): ActionLogEntry | null {
  const record = asRecord(raw)
  if (!record) {
    return null
  }
  const action = asString(record.action)
  const at = asFiniteNumber(record.at)
  if (!action || at === null) {
    return null
  }
  const roomId = asString(record.roomId) ?? roomIdFallback
  return {
    id: `${roomId}:${at}:${index}`,
    at,
    roomId,
    actorUserId: asString(record.actorUserId),
    actorUsername: asString(record.actorUsername),
    action,
    payload: record.payload ?? {},
    error: asString(record.error),
  }
}

// Snapshot actionLog rows in received order (the server sends newest
// first and caps the length at ROOM_ACTION_LOG_LIMIT).
export function parseActionLog(frame: WireMessage): ActionLogEntry[] {
  if (!Array.isArray(frame.actionLog)) {
    return []
  }
  const roomId = asString(frame.roomId) ?? ''
  const entries: ActionLogEntry[] = []
  frame.actionLog.forEach((raw, index) => {
    const entry = parseActionLogEntry(raw, roomId, index)
    if (entry) {
      entries.push(entry)
    }
  })
  return entries
}

// Distinct actors in the log for the actor filter. Keyed by user id when
// present so a rename keeps one option; labeled with the username.
export function actorOptions(entries: ActionLogEntry[]): ActorOption[] {
  const seen = new Map<string, string>()
  for (const entry of entries) {
    const key = entry.actorUserId ?? (entry.actorUsername ? `name:${entry.actorUsername}` : '')
    if (key === '' || seen.has(key)) {
      continue
    }
    seen.set(key, entry.actorUsername ?? entry.actorUserId ?? 'System')
  }
  return [...seen.entries()]
    .map(([value, label]) => ({ value, label }))
    .sort((a, b) => a.label.localeCompare(b.label))
}

export function timeWindow(preset: TimePreset, nowMs: number): { from: number | null } {
  switch (preset) {
    case 'last-5m':
      return { from: nowMs - 5 * 60 * 1000 }
    case 'last-hour':
      return { from: nowMs - 60 * 60 * 1000 }
    default:
      return { from: null }
  }
}

function matchesCategory(entry: ActionLogEntry, category: ActionLogFilters['category']): boolean {
  return category === 'all' || categoryOf(entry.action) === category
}

function matchesActor(entry: ActionLogEntry, actor: string): boolean {
  if (actor === '' || actor === 'all') {
    return true
  }
  return entry.actorUserId === actor || entry.actorUsername === actor
}

function matchesSearch(entry: ActionLogEntry, search: string): boolean {
  const needle = search.trim().toLowerCase()
  if (needle === '') {
    return true
  }
  const haystack = `${entry.action} ${entry.actorUsername ?? ''}`.toLowerCase()
  return haystack.includes(needle)
}

function matchesTime(entry: ActionLogEntry, preset: TimePreset, nowMs: number): boolean {
  const { from } = timeWindow(preset, nowMs)
  return from === null || entry.at >= from
}

export function filterActionLog(
  entries: ActionLogEntry[],
  filters: ActionLogFilters,
  nowMs: number,
): ActionLogEntry[] {
  return entries.filter(
    (entry) =>
      matchesCategory(entry, filters.category) &&
      matchesActor(entry, filters.actor) &&
      matchesSearch(entry, filters.search) &&
      matchesTime(entry, filters.timePreset, nowMs),
  )
}

// HH:MM:SS in the local timezone for one log row.
export function formatLogTime(at: number): string {
  const date = new Date(at)
  const pad = (n: number): string => n.toString().padStart(2, '0')
  return `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`
}

export const EMPTY_FILTERS: ActionLogFilters = {
  category: 'all',
  actor: 'all',
  search: '',
  timePreset: 'all',
}

export function useActionLog(socket: RoomSocket) {
  const entries = ref<ActionLogEntry[]>([])
  const category = ref<ActionLogFilters['category']>('all')
  const actor = ref('all')
  const search = ref('')
  const timePreset = ref<TimePreset>('all')

  function onSnapshot(message: WireMessage): void {
    entries.value = parseActionLog(unwrapPayload(message))
  }

  const off = socket.on('room:snapshot', onSnapshot)

  function dispose(): void {
    off()
  }

  onUnmounted(dispose)

  const filters = computed<ActionLogFilters>(() => ({
    category: category.value,
    actor: actor.value,
    search: search.value,
    timePreset: timePreset.value,
  }))

  // `Date.now()` is read in the computed so the time preset stays live.
  const filtered = computed<ActionLogEntry[]>(() =>
    filterActionLog(entries.value, filters.value, Date.now()),
  )

  const actors = computed<ActorOption[]>(() => actorOptions(entries.value))

  function clearFilters(): void {
    category.value = 'all'
    actor.value = 'all'
    search.value = ''
    timePreset.value = 'all'
  }

  return {
    entries,
    filtered,
    actors,
    category,
    actor,
    search,
    timePreset,
    clearFilters,
    dispose,
  }
}

export type ActionLogController = ReturnType<typeof useActionLog>

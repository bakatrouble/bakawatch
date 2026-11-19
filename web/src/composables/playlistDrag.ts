// Playlist rows: YouTube thumbnails, the pinned current item, and live
// drag-and-drop reorder. While dragging, the displayed order updates on every
// hover; the server gets one playlist:reorder on drop (remove `from`, insert
// at `to`), computed from the order at drag start and the final order.
import { type ComputedRef, computed, type Ref, ref } from 'vue'
import { extractYouTubeVideoId } from '../player/youtube'

// YouTube thumbnails come from the video id; other sources get no thumbnail.
export function thumbnailFor(sourceUrl: string | null | undefined): string | null {
  const id = sourceUrl ? extractYouTubeVideoId(sourceUrl) : null
  return id === null ? null : `https://i.ytimg.com/vi/${id}/mqdefault.jpg`
}

export interface PlaylistRow<T> {
  item: T
  index: number
}

interface DragOptions<T extends { id: string }> {
  canMutate: () => boolean
  items: () => T[]
  currentIndex: () => number
  moveItem: (from: number, to: number) => boolean
}

export function usePlaylistDrag<T extends { id: string }>(
  options: DragOptions<T>,
): {
  rows: ComputedRef<PlaylistRow<T>[]>
  dragId: Ref<string | null>
  hoverId: Ref<string | null>
  canDrag: (index: number) => boolean
  onDragStart: (event: DragEvent, id: string) => void
  onDragOver: (event: DragEvent, id: string) => void
  onDrop: (event: DragEvent) => void
  onDragEnd: () => void
} {
  const dragId = ref<string | null>(null)
  const hoverId = ref<string | null>(null)
  // Displayed server order while dragging; null means "use the snapshot".
  const dragOrder = ref<string[] | null>(null)
  let startOrder: string[] = []

  function snapshotIds(): string[] {
    return options.items().map((item) => item.id)
  }

  function pinnedId(): string | null {
    return options.items()[options.currentIndex()]?.id ?? null
  }

  // Current item first; the rest in the (possibly mid-drag) order.
  const rows = computed<PlaylistRow<T>[]>(() => {
    const all = options.items()
    const byId = new Map(all.map((item, index) => [item.id, { item, index }]))
    const order = dragOrder.value ?? snapshotIds()
    const pinned = pinnedId()
    const ordered = order.flatMap((id) => {
      const row = byId.get(id)
      return row ? [row] : []
    })
    return [
      ...ordered.filter((row) => row.item.id === pinned),
      ...ordered.filter((row) => row.item.id !== pinned),
    ]
  })

  function canDrag(index: number): boolean {
    return options.canMutate() && index !== options.currentIndex()
  }

  function onDragStart(event: DragEvent, id: string): void {
    if (dragId.value !== null || pinnedId() === id) {
      return
    }
    dragId.value = id
    startOrder = snapshotIds()
    dragOrder.value = null
    event.dataTransfer?.setData('text/plain', id)
    if (event.dataTransfer) {
      event.dataTransfer.effectAllowed = 'move'
    }
  }

  function onDragOver(event: DragEvent, id: string): void {
    const dragging = dragId.value
    if (dragging === null || id === pinnedId()) {
      return
    }
    event.preventDefault()
    hoverId.value = id
    const order = dragOrder.value ?? snapshotIds()
    const from = order.indexOf(dragging)
    const to = order.indexOf(id)
    if (from === -1 || to === -1 || from === to) {
      return
    }
    const next = order.slice()
    next.splice(from, 1)
    next.splice(to, 0, dragging)
    dragOrder.value = next
  }

  function onDragEnd(): void {
    const dragging = dragId.value
    const finalOrder = dragOrder.value
    dragId.value = null
    hoverId.value = null
    dragOrder.value = null
    if (dragging === null || finalOrder === null) {
      return
    }
    const from = startOrder.indexOf(dragging)
    const to = finalOrder.indexOf(dragging)
    if (from !== -1 && to !== -1 && from !== to) {
      options.moveItem(from, to)
    }
  }

  function onDrop(event: DragEvent): void {
    event.preventDefault()
    onDragEnd()
  }

  return { rows, dragId, hoverId, canDrag, onDragStart, onDragOver, onDrop, onDragEnd }
}

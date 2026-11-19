// Playlist row helpers: YouTube thumbnail URLs and drag-and-drop reorder state.
// Drop handling sends playlist:reorder through the caller's moveItem: the row
// lands at the drop row's index (the server removes `from`, then inserts at `to`).
import { type Ref, ref } from 'vue'
import { extractYouTubeVideoId } from '../player/youtube'

// YouTube thumbnails come from the video id; other sources get no thumbnail.
export function thumbnailFor(sourceUrl: string | null | undefined): string | null {
  const id = sourceUrl ? extractYouTubeVideoId(sourceUrl) : null
  return id === null ? null : `https://i.ytimg.com/vi/${id}/mqdefault.jpg`
}

export function usePlaylistDrag(
  canMutate: () => boolean,
  moveItem: (from: number, to: number) => boolean,
) {
  const dragFrom: Ref<number | null> = ref(null)
  const dropAt: Ref<number | null> = ref(null)

  function onDragStart(event: DragEvent, index: number): void {
    if (!canMutate()) {
      return
    }
    dragFrom.value = index
    event.dataTransfer?.setData('text/plain', String(index))
    if (event.dataTransfer) {
      event.dataTransfer.effectAllowed = 'move'
    }
  }

  function onDragOver(event: DragEvent, index: number): void {
    if (dragFrom.value === null) {
      return
    }
    event.preventDefault()
    dropAt.value = index
  }

  function onDragEnd(): void {
    dragFrom.value = null
    dropAt.value = null
  }

  function onDrop(event: DragEvent, index: number): void {
    event.preventDefault()
    const from = dragFrom.value
    onDragEnd()
    if (from !== null && from !== index) {
      moveItem(from, index)
    }
  }

  return { dragFrom, dropAt, onDragStart, onDragOver, onDrop, onDragEnd }
}

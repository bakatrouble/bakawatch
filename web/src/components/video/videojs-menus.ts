// Control-bar picker components for the hand-rolled video.js wrapper.
// Built with the documented classic Component API: extend the MenuButton
// and MenuItem bases from getComponent, registerComponent, controlBar
// addChild. Each menu reads its rows from the child options and reports
// the choice back through a player event the wrapper re-emits to Vue.
import videojs from 'video.js'
import type Component from 'video.js/dist/types/component'
import type Player from 'video.js/dist/types/player'

export interface PickerRow {
  id: string | null
  label: string
}

// Option bag for the picker children. className keeps the bag assignable
// to the base Component constructor options.
interface PickerChildOptions {
  className?: string
  label?: string
  selectable?: boolean
  title?: string
  streamId?: string | null
  captionId?: string | null
  rows?: PickerRow[]
  current?: string | null
}

const MenuButtonBase = videojs.getComponent('MenuButton')
const MenuItemBase = videojs.getComponent('MenuItem')

function rowsOf(button: Component): { rows: PickerRow[]; current: string | null } {
  const options = button.options_ as PickerChildOptions | undefined
  return { rows: options?.rows ?? [], current: options?.current ?? null }
}

function setControlText(button: Component, text: string): void {
  ;(button as unknown as { controlText(text: string): void }).controlText(text)
}

function setSelected(item: Component, selected: boolean): void {
  ;(item as unknown as { selected(selected: boolean): void }).selected(selected)
}

class StreamItem extends MenuItemBase {
  idValue: string | null = null

  constructor(player: Player, options?: PickerChildOptions) {
    super(player, options)
    this.idValue = options?.streamId ?? null
  }

  handleClick(): void {
    this.player().trigger({ type: 'room-stream-select', id: this.idValue })
  }
}

class StreamMenu extends MenuButtonBase {
  constructor(player: Player, options?: PickerChildOptions) {
    super(player, options)
    setControlText(this, 'Stream quality')
  }

  createItems(): Component[] {
    const { rows, current } = rowsOf(this)
    return rows.map((row) => {
      const item = new StreamItem(this.player(), { label: row.label, streamId: row.id })
      setSelected(item, row.id === current)
      return item
    })
  }
}

class CaptionItem extends MenuItemBase {
  idValue: string | null = null

  constructor(player: Player, options?: PickerChildOptions) {
    super(player, options)
    this.idValue = options?.captionId ?? null
  }

  handleClick(): void {
    this.player().trigger({ type: 'room-caption-select', id: this.idValue })
  }
}

class CaptionMenu extends MenuButtonBase {
  constructor(player: Player, options?: PickerChildOptions) {
    super(player, options)
    setControlText(this, 'Captions')
  }

  createItems(): Component[] {
    const { rows, current } = rowsOf(this)
    return rows.map((row) => {
      const item = new CaptionItem(this.player(), { label: row.label, captionId: row.id })
      setSelected(item, row.id === current)
      return item
    })
  }
}

export function ensurePickerComponents(): void {
  if (videojs.getComponent('RoomStreamMenu') !== undefined) {
    return
  }
  videojs.registerComponent('RoomStreamMenu', StreamMenu)
  videojs.registerComponent('RoomCaptionMenu', CaptionMenu)
}

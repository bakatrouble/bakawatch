// The payload-free playback signals the video player emits upward, which RoomPlayer maps to the
// room's sync events.
export type PlayerEvent =
    | 'ready'
    | 'play'
    | 'pause'
    | 'seeking'
    | 'seeked'
    | 'waiting'
    | 'stalled'
    | 'playing'
    | 'canplay'
    | 'loadstart'
    | 'timeupdate'
    | 'ended'
    | 'error'
    | 'autoplay-blocked';

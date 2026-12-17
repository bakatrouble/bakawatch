// The media element of the player that contains `root`: a native <video>, or the <hlsjs-video>
// wrapper for HLS. Null when the root is not inside a <video-player>, or the player has no media yet.
export function mediaElementIn(root: Element | null): Element | null {
    const host = root?.closest('video-player');
    return host?.querySelector('video, hlsjs-video') ?? null;
}

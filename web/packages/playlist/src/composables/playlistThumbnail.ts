// The thumbnail of one playlist row: the server frame when the item has one, else the
// YouTube frame for its video id, else none.

import { extractYouTubeVideoId } from '@bakawatch/player/youtube.ts';

// YouTube thumbnails come from the video id; other sources get no thumbnail.
function thumbnailFor(sourceUrl: string | null | undefined): string | null {
    const id = sourceUrl ? extractYouTubeVideoId(sourceUrl) : null;
    return id === null ? null : `https://i.ytimg.com/vi/${id}/mqdefault.jpg`;
}

// One playlist row's thumbnail: the server frame wins when the item has
// one, YouTube falls back to the video-id image, anything else gets the
// placeholder (null).
interface ThumbnailItem {
    thumbnailUrl?: string | null;
    sourceUrl?: string | null;
}

export function thumbnailForItem(item: ThumbnailItem | null | undefined): string | null {
    const server =
        typeof item?.thumbnailUrl === 'string' && item.thumbnailUrl.trim() !== ''
            ? item.thumbnailUrl
            : null;
    if (server !== null) {
        return server;
    }
    return thumbnailFor(item?.sourceUrl);
}

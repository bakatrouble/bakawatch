// Switchable audio renditions for the current item (SYNC-246). Only
// renditions with their own source (Jellyfin per-track masters) are
// published: the skin menu lists them when the player has no native audio
// tracks, and a pick goes back to the preferences composable, which swaps
// the source and stores the viewer's choice. Paired yt-dlp renditions never
// reach this list, so their native menu is unchanged.
import { ref } from 'vue';
import type { AudioChoice } from './media-choices';

const published = ref<readonly AudioChoice[]>([]);
const selectedId = ref<string | null>(null);
let chooser: ((id: string) => void) | null = null;

// The composable publishes the current item's switchable renditions and the
// effective selection (the stored choice, else the default).
export function publishSwitchableAudio(
    audios: readonly AudioChoice[],
    selected: string | null,
): void {
    published.value = audios.filter((audio) => audio.src !== null);
    selectedId.value = selected;
}

// The preferences composable registers its chooser while it is mounted.
export function registerAudioChooser(next: ((id: string) => void) | null): void {
    chooser = next;
}

export function chooseSwitchableAudio(id: string): void {
    chooser?.(id);
}

export function useSwitchableAudio() {
    return { published, selectedId };
}

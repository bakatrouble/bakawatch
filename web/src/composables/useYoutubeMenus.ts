// Menu state for the YouTube control bar: caption tracks and playback
// quality read from the IFrame API and applied locally. YouTube items
// carry no server stream/caption choices, so nothing here sends a viewer
// preference message.
import { ref } from 'vue';
import {
    type CaptionTrackInfo,
    type QualityLevelInfo,
    readCaptions,
    readQualityLevels,
    setCaptionTrack,
    setQualityLevel,
    type YTPlayer,
} from '../player/youtube-api';

export function useYoutubeMenus(getPlayer: () => YTPlayer | null) {
    const captionTracks = ref<CaptionTrackInfo[]>([]);
    const captionSelected = ref<string | null>(null);
    const qualityLevels = ref<QualityLevelInfo[]>([]);
    const qualitySelected = ref<string | null>(null);

    // Convergent read of both menus; safe to poll (the player is the source
    // of truth, optimistic local picks converge on the next tick).
    function refreshMenus(): void {
        const player = getPlayer();
        const captions = readCaptions(player);
        captionTracks.value = captions.tracks;
        captionSelected.value = captions.selected;
        const quality = readQualityLevels(player);
        qualityLevels.value = quality.levels;
        qualitySelected.value = quality.selected;
    }

    function chooseCaption(code: string | null): void {
        if (setCaptionTrack(getPlayer(), code)) {
            captionSelected.value = code;
        }
    }

    function chooseQuality(id: string | null): void {
        if (setQualityLevel(getPlayer(), id)) {
            qualitySelected.value = id;
        }
    }

    return {
        captionTracks,
        captionSelected,
        qualityLevels,
        qualitySelected,
        refreshMenus,
        chooseCaption,
        chooseQuality,
    };
}

export type YoutubeMenus = ReturnType<typeof useYoutubeMenus>;

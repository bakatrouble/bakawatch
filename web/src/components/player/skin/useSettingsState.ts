// Store-derived state for the settings menu: quality, audio, captions and speed. The menu
// component owns open and submenu state; this file reads the player store and keeps the
// labels and option lists in sync.
import {
    selectAudioTrack,
    selectPlaybackRate,
    selectQuality,
    selectTextTrack,
    type VideoPlayerStore,
} from '@videojs/html';
import { computed, ref, watch } from 'vue';
import { useSwitchableAudio } from '../../../player/audio-choices';

export function useSettingsState() {
    const switchable = useSwitchableAudio();
    const qualityValue = ref('auto');
    const qualityHint = ref('Auto');
    const qualityOptions = ref<Array<{ id: string; label: string }>>([]);
    const hasQuality = ref(false);
    const hasAudio = ref(false);
    const audioHint = ref('');
    const hasCaptions = ref(false);
    const captionsHint = ref('Off');
    const speedValue = ref(1);
    const speedHint = ref('1×');
    const speedOptions = ref<readonly number[]>([0.5, 0.75, 1, 1.25, 1.5, 2]);

    // The store the menu last read; the audio list also follows the published
    // switchable renditions, which can change without a store update.
    let lastStore: VideoPlayerStore | null = null;

    function refreshAudio(store: VideoPlayerStore | null): void {
        const switchableList = switchable.published.value;
        if (switchableList.length > 0) {
            hasAudio.value = switchableList.length > 1;
            const selected = switchableList.find(
                (choice) => choice.id === switchable.selectedId.value,
            );
            audioHint.value = (selected ?? switchableList[0])?.label ?? '';
            return;
        }
        if (!store) {
            hasAudio.value = false;
            return;
        }
        try {
            const audio = selectAudioTrack(store.state);
            const list = audio?.audioTrackList ?? [];
            hasAudio.value = list.length > 1;
            audioHint.value = list.find((track) => track.enabled)?.label ?? list[0]?.label ?? '';
        } catch {
            hasAudio.value = false;
        }
    }

    watch([switchable.published, switchable.selectedId], () => refreshAudio(lastStore));

    function refresh(store: VideoPlayerStore | null): void {
        if (!store) {
            return;
        }
        lastStore = store;
        try {
            const quality = selectQuality(store.state);
            const list = quality?.videoRenditionList ?? [];
            hasQuality.value = list.length > 0;
            const selected = list.find((rendition) => rendition.selected) ?? null;
            const active = quality?.activeVideoRendition ?? null;
            const shown = selected ?? active;
            qualityValue.value = selected?.id ?? 'auto';
            const size = shown?.height && shown.height > 0 ? shown.height : null;
            qualityHint.value = size ? `${size}p` : 'Auto';
            qualityOptions.value = [
                { id: 'auto', label: 'Auto' },
                ...list.map((rendition) => ({
                    id: rendition.id,
                    label:
                        rendition.height && rendition.height > 0
                            ? `${rendition.height}p`
                            : (rendition.id ?? ''),
                })),
            ];
        } catch {
            hasQuality.value = false;
        }
        refreshAudio(store);
        try {
            const text = selectTextTrack(store.state);
            const tracks = (text?.textTrackList ?? []).filter(
                (track) => track.kind === 'captions' || track.kind === 'subtitles',
            );
            hasCaptions.value = tracks.length > 0;
            const showing = tracks.find((track) => track.mode === 'showing');
            captionsHint.value = showing?.label ?? 'Off';
        } catch {
            hasCaptions.value = false;
        }
        try {
            const rate = selectPlaybackRate(store.state);
            speedValue.value = rate?.playbackRate ?? 1;
            speedHint.value = `${speedValue.value}×`;
            if (rate && rate.playbackRates.length > 0) {
                speedOptions.value = rate.playbackRates;
            }
        } catch {
            // Engine mid-rebuild.
        }
    }

    const qualityItems = computed(() =>
        qualityOptions.value.map((option) => ({ value: option.id, label: option.label })),
    );
    const speedItems = computed(() =>
        speedOptions.value.map((rate) => ({ value: String(rate), label: `${rate}×` })),
    );

    return {
        qualityValue,
        qualityHint,
        qualityOptions,
        hasQuality,
        hasAudio,
        audioHint,
        hasCaptions,
        captionsHint,
        speedValue,
        speedHint,
        speedOptions,
        refresh,
        qualityItems,
        speedItems,
    };
}

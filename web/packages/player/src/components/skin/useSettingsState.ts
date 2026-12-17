// Store-derived state for the settings menu: quality, audio, captions and speed. The menu
// component owns open and submenu state; this file reads the player store and keeps the
// labels and option lists in sync.
import { guarded } from '@bakawatch/shared/utils/guard.ts';
import {
    type VideoPlayerStore,
    selectAudioTrack,
    selectPlaybackRate,
    selectQuality,
    selectTextTrack,
} from '@videojs/html';
import { computed, ref, watch } from 'vue';

import { useSwitchableAudio } from '../../audio-choices';
import { type CaptionMenuState, useCaptionMenu } from '../../caption-format';
import { assCaptionForSelection, isAssFormat } from '../../caption-selection';
import { type QualityMenuState, useQualityMenu } from '../../quality-menu';

type SettingsValues = ReturnType<typeof createSettingsValues>;

export function useSettingsState() {
    const switchable = useSwitchableAudio();
    const captionMenu = useCaptionMenu();
    const qualityMenu = useQualityMenu();
    const values = createSettingsValues();
    // The store the menu last read; the audio and caption rows also follow
    // lists that can change without a store update: the published switchable
    // renditions and the room's caption list (which owns the styled tracks).
    let lastStore: VideoPlayerStore | null = null;

    watch([switchable.published, switchable.selectedId], () =>
        refreshAudio(lastStore, values, switchable),
    );
    watch(captionMenu, () => {
        if (lastStore) {
            refreshCaptions(lastStore, values, captionMenu.value);
        }
    });
    watch(qualityMenu, () => {
        if (lastStore) {
            refreshQuality(lastStore, values, qualityMenu.value);
        }
    });

    function refresh(store: VideoPlayerStore | null): void {
        if (!store) {
            return;
        }
        lastStore = store;
        refreshQuality(store, values, qualityMenu.value);
        refreshAudio(store, values, switchable);
        refreshCaptions(store, values, captionMenu.value);
        refreshSpeed(store, values);
    }

    const { qualityItems, speedItems } = createMenuItems(values);

    return {
        ...values,
        // A quality pick from the stream list (ladder): reported as a stream
        // change; 'auto' clears the pick and loads the item source.
        applyStreamQuality: (id: string) => qualityMenu.value.pick(id === 'auto' ? null : id),
        qualityItems,
        refresh,
        speedItems,
    };
}

// The reactive values the menu binds, created away from the refreshers so each
// side stays a short list.
function createSettingsValues() {
    return {
        audioHint: ref(''),
        captionsHint: ref('Off'),
        hasAudio: ref(false),
        hasCaptions: ref(false),
        hasQuality: ref(false),
        qualityFromStreams: ref(false),
        qualityHint: ref('Auto'),
        qualityOptions: ref<{ id: string; label: string }[]>([]),
        qualityValue: ref('auto'),
        speedHint: ref('1×'),
        speedOptions: ref<readonly number[]>([0.5, 0.75, 1, 1.25, 1.5, 2]),
        speedValue: ref(1),
    };
}

function createMenuItems(values: SettingsValues) {
    return {
        qualityItems: computed(() =>
            values.qualityOptions.value.map((option) => ({
                label: option.label,
                value: option.id,
            })),
        ),
        speedItems: computed(() =>
            values.speedOptions.value.map((rate) => ({ label: `${rate}×`, value: String(rate) })),
        ),
    };
}

function refreshAudioFromStore(store: VideoPlayerStore | null, values: SettingsValues): void {
    if (!store) {
        values.hasAudio.value = false;
        return;
    }
    const read = guarded(
        'useSettingsState.refreshAudioFromStore:',
        () => {
            const audio = selectAudioTrack(store.state);
            const list = audio?.audioTrackList ?? [];
            values.hasAudio.value = list.length > 1;
            values.audioHint.value =
                list.find((track) => track.enabled)?.label ?? list[0]?.label ?? '';
            return true;
        },
        false,
    );
    if (!read) {
        values.hasAudio.value = false;
    }
}

function refreshAudio(
    store: VideoPlayerStore | null,
    values: SettingsValues,
    switchable: ReturnType<typeof useSwitchableAudio>,
): void {
    const switchableList = switchable.published.value;
    if (switchableList.length === 0) {
        refreshAudioFromStore(store, values);
        return;
    }
    values.hasAudio.value = switchableList.length > 1;
    const selected = switchableList.find((choice) => choice.id === switchable.selectedId.value);
    values.audioHint.value = (selected ?? switchableList[0])?.label ?? '';
}

function refreshQuality(
    store: VideoPlayerStore,
    values: SettingsValues,
    menu: QualityMenuState,
): void {
    // A per-quality ladder: the loaded master holds one rendition, so the
    // menu lists the streams themselves and picks load their own source.
    if (menu.separate && menu.streams.length > 0) {
        const chosen = menu.streams.find((stream) => stream.id === menu.streamId) ?? null;
        values.qualityFromStreams.value = true;
        values.hasQuality.value = true;
        values.qualityValue.value = chosen?.id ?? 'auto';
        values.qualityHint.value = chosen ? streamLabel(chosen) : 'Auto';
        values.qualityOptions.value = [
            { id: 'auto', label: 'Auto' },
            ...menu.streams.map((stream) => ({ id: stream.id, label: streamLabel(stream) })),
        ];
        return;
    }
    values.qualityFromStreams.value = false;
    const read = guarded(
        'useSettingsState.refreshQuality:',
        () => {
            const quality = selectQuality(store.state);
            const list = quality?.videoRenditionList ?? [];
            values.hasQuality.value = list.length > 0;
            const selected = list.find((rendition) => rendition.selected) ?? null;
            const shown = selected ?? quality?.activeVideoRendition ?? null;
            values.qualityValue.value = selected?.id ?? 'auto';
            values.qualityHint.value =
                shown?.height && shown.height > 0 ? `${shown.height}p` : 'Auto';
            values.qualityOptions.value = [
                { id: 'auto', label: 'Auto' },
                ...list.map((rendition) => ({
                    id: rendition.id,
                    label: renditionLabel(rendition),
                })),
            ];
            return true;
        },
        false,
    );
    if (!read) {
        values.hasQuality.value = false;
    }
}

// Menu label of one stream: its height, else its server label.
function streamLabel(stream: { height: number | null; label: string }): string {
    return stream.height !== null && stream.height > 0 ? `${stream.height}p` : stream.label;
}

// Menu label of one rendition: its height, else its id.
function renditionLabel(rendition: { height?: number | null; id?: string | null }): string {
    return rendition.height && rendition.height > 0 ? `${rendition.height}p` : (rendition.id ?? '');
}

function refreshCaptions(
    store: VideoPlayerStore,
    values: SettingsValues,
    menu: CaptionMenuState,
): void {
    const read = guarded(
        'useSettingsState.refreshCaptions:',
        () => {
            const text = selectTextTrack(store.state);
            const tracks = (text?.textTrackList ?? []).filter(
                (track) => track.kind === 'captions' || track.kind === 'subtitles',
            );
            // Styled tracks draw in the overlay and have no engine track; the row
            // exists whenever the room lists something the menu can show.
            const styled = menu.tracks.filter((track) => isAssFormat(track.format));
            values.hasCaptions.value = tracks.length + styled.length > 0;
            const styledShown = assCaptionForSelection(menu.selection, menu.tracks);
            const showing = tracks.find((track) => track.mode === 'showing');
            values.captionsHint.value = styledShown?.label ?? showing?.label ?? 'Off';
            return true;
        },
        false,
    );
    if (!read) {
        values.hasCaptions.value = false;
    }
}

function refreshSpeed(store: VideoPlayerStore, values: SettingsValues): void {
    // Engine mid-rebuild.
    guarded(
        'useSettingsState.refreshSpeed:',
        () => {
            const rate = selectPlaybackRate(store.state);
            values.speedValue.value = rate?.playbackRate ?? 1;
            values.speedHint.value = `${values.speedValue.value}×`;
            if (rate && rate.playbackRates.length > 0) {
                values.speedOptions.value = rate.playbackRates;
            }
        },
        undefined,
    );
}

// Which stream, caption track and audio rendition the viewer has for the
// current item: the stored preference when it names a choice the item still
// has, else the device state for captions and the device's last audio
// language for audio. Pure helpers; the preferences composable owns the
// socket traffic and the player.
import {
    type CaptionSelection,
    captionSelectionForDevice,
    sameLanguage,
} from '@bakawatch/player/caption-selection.ts';
import type {
    AudioChoice,
    CaptionChoice,
    StoredMediaPreference,
    StreamChoice,
} from '@bakawatch/player/media-choices.ts';
import { type ComputedRef, type Ref, computed } from 'vue';

// The streams the player offers for the viewer's audio: the chosen switchable
// rendition's own quality ladder (each master carries that rendition's audio),
// else the item's list. A chosen rendition with no ladder offers none, so a
// pinned quality cannot replace its source with another rendition's.
export function streamsForAudio(lists: {
    audioId: Ref<string | null>;
    audios: Ref<AudioChoice[]>;
    streams: Ref<StreamChoice[]>;
}): ComputedRef<StreamChoice[]> {
    return computed(() => {
        const chosen = lists.audios.value.find(
            (audio) => audio.id === lists.audioId.value && audio.src !== null,
        );
        return chosen ? chosen.streams : lists.streams.value;
    });
}

// The sources the item plays for the viewer's choice, against the streams
// from streamsForAudio. A chosen stream with its own src plays that src, which
// already carries the chosen audio; null keeps the next source. A chosen audio
// rendition with its own source (Jellyfin: a per-track master) plays that
// source, the labeled default included: a deliberate pick never falls back to
// the item's base source, whose audio Jellyfin picks on its own.
export function preferredSources(lists: {
    audioId: Ref<string | null>;
    audios: Ref<AudioChoice[]>;
    streamId: Ref<string | null>;
    streams: Ref<StreamChoice[]>;
}) {
    const preferredSrc = computed<string | null>(() => {
        if (lists.streamId.value === null) {
            return null;
        }
        const choice = lists.streams.value.find((stream) => stream.id === lists.streamId.value);
        return choice && choice.src !== '' ? choice.src : null;
    });
    const preferredAudioSrc = computed<string | null>(() => {
        if (lists.audioId.value === null) {
            return null;
        }
        const choice = lists.audios.value.find((audio) => audio.id === lists.audioId.value);
        return choice && choice.src !== null ? choice.src : null;
    });
    return { preferredAudioSrc, preferredSrc };
}

export interface DeviceTrackPrefs {
    audioLanguage: string | null;
    subtitleIndex: number | null;
    subtitleLanguage: string | null;
    subtitlesEnabled: 'on' | 'off' | null;
}

export interface ItemTrackLists {
    audios: readonly AudioChoice[];
    captions: readonly CaptionChoice[];
    streams: readonly StreamChoice[];
}

export interface ResolvedSelection {
    audioId: string | null;
    captionSelection: CaptionSelection;
    streamId: string | null;
}

// Each field: the server's value when it holds one, else the saved one.
export function mergePreference(
    server: StoredMediaPreference | null,
    saved: StoredMediaPreference | null,
): StoredMediaPreference | null {
    if (server === null && saved === null) {
        return null;
    }
    return {
        audioTrackId: server?.audioTrackId ?? saved?.audioTrackId ?? null,
        streamId: server?.streamId ?? saved?.streamId ?? null,
        textTrackId: server?.textTrackId ?? saved?.textTrackId ?? null,
    };
}

// The first rendition of the item whose language is the viewer's last
// picked audio language; null when none matches (the item default plays).
function audioForLanguage(audios: readonly AudioChoice[], language: string | null): string | null {
    if (language === null) {
        return null;
    }
    const match = audios.find(
        (audio) => audio.language !== null && sameLanguage(audio.language, language),
    );
    return match?.id ?? null;
}

export function resolveSelection(
    pref: StoredMediaPreference | null,
    lists: ItemTrackLists,
    device: DeviceTrackPrefs,
): ResolvedSelection {
    const streamId =
        pref?.streamId && lists.streams.some((stream) => stream.id === pref.streamId)
            ? pref.streamId
            : null;
    const storedTrack = pref?.textTrackId ?? null;
    const captionSelection: CaptionSelection =
        storedTrack !== null && lists.captions.some((track) => track.id === storedTrack)
            ? { id: storedTrack, kind: 'track' }
            : captionSelectionForDevice(
                  device.subtitlesEnabled,
                  device.subtitleLanguage,
                  lists.captions,
                  device.subtitleIndex,
              );
    const storedAudio =
        pref?.audioTrackId && lists.audios.some((audio) => audio.id === pref.audioTrackId)
            ? pref.audioTrackId
            : null;
    return {
        audioId: storedAudio ?? audioForLanguage(lists.audios, device.audioLanguage),
        captionSelection,
        streamId,
    };
}

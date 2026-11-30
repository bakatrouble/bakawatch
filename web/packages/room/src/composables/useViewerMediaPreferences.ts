// Per-viewer stream/caption choices. Parses the snapshot item
// extras (`mediaStreams`/`textTracks`) for the whole playlist plus the
// viewer's own stored preferences (`participants[self].preferences`), sends
// viewer:media:preferences {itemId, streamId?, textTrackId?} on change
// (`null` clears a key), and applies caption tracks to the player element
// directly so captions never remount the player. The chosen non-default
// stream surfaces as `preferredSrc` for the page to feed the player.
//
// Captions have three states: no choice yet keeps the item
// default, an explicit off, and a chosen track. The server preference cannot
// tell "off" from "no choice" (`textTrackId: null` clears the key), so off is
// kept client-side and in the device prefs store together with the preferred
// language; the per-item track preference still wins for its item.

import type { RoomSocket, WireMessage } from '@bakawatch/api/realtime/ws.ts';
import { publishSwitchableAudio, registerAudioChooser } from '@bakawatch/player/audio-choices.ts';
import { autoDubbedLabelSet, setAutoDubbedAudioLabels } from '@bakawatch/player/auto-tracks.ts';
import {
    publishUnavailableCaptions,
    registerCaptionPicker,
} from '@bakawatch/player/caption-choices.ts';
import {
    CAPTIONS_OFF_SELECTION,
    type CaptionPick,
    type CaptionSelection,
    captionLabelForSelection,
    captionLanguageForTrack,
    captionSelectionForDevice,
    DEFAULT_CAPTION_SELECTION,
} from '@bakawatch/player/caption-selection.ts';
import type { RoomPlayerApi } from '@bakawatch/player/components/RoomPlayer.vue';
import { loadMediaChoice, saveMediaChoice } from '@bakawatch/player/media-choice-storage.ts';
import {
    type AudioChoice,
    type CaptionChoice,
    parseItemMediaChoices,
    parseOwnPreferences,
    type StoredMediaPreference,
    type StreamChoice,
} from '@bakawatch/player/media-choices.ts';
import { unwrapPayload } from '@bakawatch/playlist/composables/usePlaylist.ts';
import { useDevicePrefsStore } from '@bakawatch/shared/stores/device-prefs.ts';
import { logPreferenceSend } from '@bakawatch/shared/telemetry/events.ts';
import { computed, onUnmounted, ref, watch } from 'vue';

interface ViewerMediaPreferencesOptions {
    socket: RoomSocket;
    getRoomId: () => string;
    getItemId: () => string | null;
    getSelfUid: () => string | null;
    getPlayer: () => RoomPlayerApi | null;
    // Preference writes are room mutations; guests are not allowed to mutate.
    canSend: () => boolean;
}

export function useViewerMediaPreferences(options: ViewerMediaPreferencesOptions) {
    const devicePrefs = useDevicePrefsStore();
    const streams = ref<StreamChoice[]>([]);
    const captions = ref<CaptionChoice[]>([]);
    const audios = ref<AudioChoice[]>([]);
    // Null means the default: default stream and audio, server-default captions.
    const streamId = ref<string | null>(null);
    // Three-state caption choice; see the module comment.
    const captionSelection = ref<CaptionSelection>(DEFAULT_CAPTION_SELECTION);
    const audioId = ref<string | null>(null);
    // Full-playlist choices from the last snapshot (controls can move the
    // current item without a snapshot following immediately). Audios ride
    // along so the skin can mark auto-dubbed labels without a second map.
    const choicesByItem = new Map<
        string,
        {
            streams: StreamChoice[];
            captions: CaptionChoice[];
            audios: AudioChoice[];
            unavailableCaptions: string[];
        }
    >();
    let stored = new Map<string, StoredMediaPreference>();

    // A chosen non-default stream with its own src plays that src through the
    // existing src binding; null keeps the room-default source untouched.
    const preferredSrc = computed<string | null>(() => {
        if (streamId.value === null) {
            return null;
        }
        const choice = streams.value.find((stream) => stream.id === streamId.value);
        return choice && choice.src !== '' ? choice.src : null;
    });

    // A chosen audio rendition with its own source (Jellyfin: a per-track
    // master) plays that source, the labeled default included: a deliberate
    // pick never falls back to the item's base source, whose audio Jellyfin
    // picks on its own. It takes precedence over the stream choice, since
    // each such source already carries its audio.
    const preferredAudioSrc = computed<string | null>(() => {
        if (audioId.value === null) {
            return null;
        }
        const choice = audios.value.find((audio) => audio.id === audioId.value);
        return choice && choice.src !== null ? choice.src : null;
    });

    function send(itemId: string, fields: Record<string, string | null>): void {
        if (!options.canSend()) {
            return;
        }
        // Keys only (streamId/textTrackId), never values; the item id is hashed.
        for (const key of Object.keys(fields)) {
            logPreferenceSend(itemId, key);
        }
        options.socket.send({
            type: 'viewer:media:preferences',
            roomId: options.getRoomId(),
            itemId,
            ...fields,
        });
    }

    function chooseStream(id: string | null): void {
        const itemId = options.getItemId();
        if (!itemId) {
            return;
        }
        if (id !== null && !streams.value.some((stream) => stream.id === id)) {
            return;
        }
        streamId.value = id;
        send(itemId, { streamId: id });
        persistChoice(itemId);
    }

    // The viewer's whole choice for one item, kept in localStorage so a server
    // restart, a reload or a leave does not lose it (see media-choice-storage).
    function persistChoice(itemId: string): void {
        saveMediaChoice(options.getRoomId(), itemId, {
            streamId: streamId.value,
            textTrackId: captionSelection.value.kind === 'track' ? captionSelection.value.id : null,
            audioTrackId: audioId.value,
        });
    }

    // Each field: the server's value when it holds one, else the saved one.
    function mergePreference(
        server: StoredMediaPreference | null,
        saved: StoredMediaPreference | null,
    ): StoredMediaPreference | null {
        if (server === null && saved === null) {
            return null;
        }
        return {
            streamId: server?.streamId ?? saved?.streamId ?? null,
            textTrackId: server?.textTrackId ?? saved?.textTrackId ?? null,
            audioTrackId: server?.audioTrackId ?? saved?.audioTrackId ?? null,
        };
    }

    // Send the fields of `choice` that the server does not hold (`server`), so
    // the presence entry matches the restored choice again.
    function restoreToServer(
        itemId: string,
        choice: StoredMediaPreference,
        server: StoredMediaPreference | null,
    ): void {
        const fields: Record<string, string> = {};
        if (choice.streamId !== null && choice.streamId !== server?.streamId) {
            fields.streamId = choice.streamId;
        }
        if (choice.textTrackId !== null && choice.textTrackId !== server?.textTrackId) {
            fields.textTrackId = choice.textTrackId;
        }
        if (choice.audioTrackId !== null && choice.audioTrackId !== server?.audioTrackId) {
            fields.audioTrackId = choice.audioTrackId;
        }
        if (Object.keys(fields).length > 0) {
            send(itemId, fields);
        }
    }

    function chooseAudio(id: string): void {
        const itemId = options.getItemId();
        if (!itemId) {
            return;
        }
        const choice = audios.value.find((audio) => audio.id === id);
        if (!choice || choice.src === null) {
            return;
        }
        audioId.value = id;
        send(itemId, { audioTrackId: id });
        persistChoice(itemId);
        publishAudio();
    }

    // Record a control-bar pick: a chosen track, captions off, or on with the
    // viewer's preferred/default track. Only user picks land here, so this is
    // the only place the device state changes; the player applying an item
    // default stays silent.
    function chooseCaption(pick: CaptionPick): void {
        const itemId = options.getItemId();
        if (!itemId) {
            return;
        }
        let selection: CaptionSelection;
        if (pick.kind === 'track') {
            const track = captions.value.find((entry) => entry.label === pick.label) ?? null;
            if (!track) {
                return;
            }
            selection = { kind: 'track', id: track.id };
            devicePrefs.subtitlesEnabled = 'on';
            devicePrefs.subtitleLanguage = captionLanguageForTrack(track);
        } else if (pick.kind === 'off') {
            selection = CAPTIONS_OFF_SELECTION;
            devicePrefs.subtitlesEnabled = 'off';
        } else {
            selection = captionSelectionForDevice(
                'on',
                devicePrefs.subtitleLanguage,
                captions.value,
            );
            devicePrefs.subtitlesEnabled = 'on';
        }
        captionSelection.value = selection;
        // Off clears the per-item track (the wire cannot store "off"), so a
        // reload falls back to the device state instead of a stale track.
        if (pick.kind !== 'on') {
            send(itemId, { textTrackId: selection.kind === 'track' ? selection.id : null });
        }
        persistChoice(itemId);
        applyCaptionToPlayer();
    }

    // Show the item's selection on the player-owned caption tracks. The v10
    // wrapper adds the <track> elements for same-origin sources, so this only
    // flips the showing/disabled mode and never touches the DOM: modes
    // converge from both this call and the player's own watcher.
    function applyCaptionToPlayer(): void {
        const media = options.getPlayer()?.getMediaElement() ?? null;
        if (!media || captions.value.length === 0) {
            return;
        }
        const wanted = captionLabelForSelection(captionSelection.value, captions.value);
        const managed = new Set(captions.value.map((track) => track.label));
        const list = media.textTracks;
        for (let index = 0; index < list.length; index += 1) {
            const track = list[index];
            if (!(track instanceof TextTrack) || !managed.has(track.label)) {
                continue;
            }
            track.mode = wanted !== null && track.label === wanted ? 'showing' : 'disabled';
        }
    }

    // Resolve the current item against the last snapshot: choices plus the
    // stored preference when it names a choice that still exists; otherwise
    // the default (and the player keeps whatever it is already showing).
    // Publish the switchable audio list and the effective selection to the
    // skin menu (the stored choice when it still exists, else the default).
    function publishAudio(): void {
        const selected = audioId.value ?? audios.value.find((audio) => audio.isDefault)?.id ?? null;
        publishSwitchableAudio(audios.value, selected);
    }

    function resolveCurrent(): void {
        const itemId = options.getItemId();
        const choices = itemId ? (choicesByItem.get(itemId) ?? null) : null;
        streams.value = choices?.streams ?? [];
        captions.value = choices?.captions ?? [];
        audios.value = choices?.audios ?? [];
        publishUnavailableCaptions(choices?.unavailableCaptions ?? []);
        // The skin matches its audio tracks by label, so it only needs the
        // current item's auto-dubbed labels, not the full audio list.
        setAutoDubbedAudioLabels(autoDubbedLabelSet(choices?.audios ?? []));
        const serverPref = itemId ? (stored.get(itemId) ?? null) : null;
        const savedPref = itemId ? loadMediaChoice(options.getRoomId(), itemId) : null;
        const pref = mergePreference(serverPref, savedPref);
        // Fields the server does not hold (after a restart the presence entry is
        // gone, or a field was never sent) go back to the server from the saved copy.
        if (itemId && pref !== null) {
            restoreToServer(itemId, pref, serverPref);
        }
        streamId.value =
            pref?.streamId && streams.value.some((stream) => stream.id === pref.streamId)
                ? pref.streamId
                : null;
        const storedTrack = pref?.textTrackId ?? null;
        captionSelection.value =
            storedTrack !== null && captions.value.some((track) => track.id === storedTrack)
                ? { kind: 'track', id: storedTrack }
                : captionSelectionForDevice(
                      devicePrefs.subtitlesEnabled,
                      devicePrefs.subtitleLanguage,
                      captions.value,
                  );
        audioId.value =
            pref?.audioTrackId && audios.value.some((audio) => audio.id === pref.audioTrackId)
                ? pref.audioTrackId
                : null;
        publishAudio();
        applyCaptionToPlayer();
    }

    function onSnapshot(message: WireMessage): void {
        const frame = unwrapPayload(message);
        stored = parseOwnPreferences(frame, options.getSelfUid());
        choicesByItem.clear();
        const playlist = frame.playlist;
        if (Array.isArray(playlist)) {
            for (const raw of playlist) {
                const record =
                    typeof raw === 'object' && raw !== null
                        ? (raw as Record<string, unknown>)
                        : null;
                const id = record && typeof record.id === 'string' ? record.id : null;
                if (id) {
                    const parsed = parseItemMediaChoices(raw);
                    choicesByItem.set(id, {
                        streams: parsed.streams,
                        captions: parsed.captions,
                        audios: parsed.audios,
                        unavailableCaptions: parsed.unavailableCaptions,
                    });
                }
            }
        }
        resolveCurrent();
    }

    const stopWatch = watch(
        () => options.getItemId(),
        () => resolveCurrent(),
    );
    const offSnapshot = options.socket.on('room:snapshot', onSnapshot);
    registerAudioChooser(chooseAudio);
    registerCaptionPicker(chooseCaption);
    onUnmounted(() => {
        stopWatch();
        offSnapshot();
        registerAudioChooser(null);
        registerCaptionPicker(null);
    });

    return {
        streams,
        captions,
        audios,
        streamId,
        captionSelection,
        audioId,
        preferredSrc,
        preferredAudioSrc,
        chooseStream,
        chooseCaption,
        chooseAudio,
        onPlayerReady: applyCaptionToPlayer,
    };
}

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
    DEFAULT_CAPTION_SELECTION,
    captionLabelForSelection,
    captionLanguageForTrack,
    captionSelectionForDevice,
} from '@bakawatch/player/caption-selection.ts';
import type { RoomPlayerApi } from '@bakawatch/player/components/RoomPlayer.vue';
import { loadMediaChoice, saveMediaChoice } from '@bakawatch/player/media-choice-storage.ts';
import {
    type AudioChoice,
    type CaptionChoice,
    type StoredMediaPreference,
    type StreamChoice,
    parseItemMediaChoices,
    parseOwnPreferences,
} from '@bakawatch/player/media-choices.ts';
import { unwrapPayload } from '@bakawatch/playlist/composables/usePlaylist.ts';
import { useDevicePrefsStore } from '@bakawatch/shared/stores/device-prefs.ts';
import { logPreferenceSend } from '@bakawatch/shared/telemetry/events.ts';
import { type Ref, computed, onUnmounted, ref, watch } from 'vue';

interface ViewerMediaPreferencesOptions {
    socket: RoomSocket;
    getRoomId: () => string;
    getItemId: () => string | null;
    getSelfUid: () => string | null;
    getPlayer: () => RoomPlayerApi | null;
    // Preference writes are room mutations; guests are not allowed to mutate.
    canSend: () => boolean;
}

interface ItemMediaChoices {
    streams: StreamChoice[];
    captions: CaptionChoice[];
    audios: AudioChoice[];
    unavailableCaptions: string[];
}

interface ViewerMediaState {
    audioId: Ref<string | null>;
    audios: Ref<AudioChoice[]>;
    captionSelection: Ref<CaptionSelection>;
    captions: Ref<CaptionChoice[]>;
    choicesByItem: Map<string, ItemMediaChoices>;
    devicePrefs: ReturnType<typeof useDevicePrefsStore>;
    options: ViewerMediaPreferencesOptions;
    stored: Map<string, StoredMediaPreference>;
    streamId: Ref<string | null>;
    streams: Ref<StreamChoice[]>;
}

interface RestoreInput {
    choice: StoredMediaPreference;
    itemId: string;
    server: StoredMediaPreference | null;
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
        audioTrackId: server?.audioTrackId ?? saved?.audioTrackId ?? null,
        streamId: server?.streamId ?? saved?.streamId ?? null,
        textTrackId: server?.textTrackId ?? saved?.textTrackId ?? null,
    };
}

function createState(options: ViewerMediaPreferencesOptions): ViewerMediaState {
    return {
        audioId: ref<string | null>(null),
        audios: ref<AudioChoice[]>([]),
        captionSelection: ref<CaptionSelection>(DEFAULT_CAPTION_SELECTION),
        captions: ref<CaptionChoice[]>([]),
        choicesByItem: new Map<string, ItemMediaChoices>(),
        devicePrefs: useDevicePrefsStore(),
        options,
        stored: new Map<string, StoredMediaPreference>(),
        streamId: ref<string | null>(null),
        streams: ref<StreamChoice[]>([]),
    };
}

// A chosen non-default stream with its own src plays that src through the
// existing src binding; null keeps the room-default source untouched.
function preferredSources(state: ViewerMediaState) {
    const preferredSrc = computed<string | null>(() => {
        if (state.streamId.value === null) {
            return null;
        }
        const choice = state.streams.value.find((stream) => stream.id === state.streamId.value);
        return choice && choice.src !== '' ? choice.src : null;
    });
    // A chosen audio rendition with its own source (Jellyfin: a per-track
    // master) plays that source, the labeled default included: a deliberate
    // pick never falls back to the item's base source, whose audio Jellyfin
    // picks on its own. It takes precedence over the stream choice, since
    // each such source already carries its audio.
    const preferredAudioSrc = computed<string | null>(() => {
        if (state.audioId.value === null) {
            return null;
        }
        const choice = state.audios.value.find((audio) => audio.id === state.audioId.value);
        return choice && choice.src !== null ? choice.src : null;
    });
    return { preferredAudioSrc, preferredSrc };
}

function sendPreferences(
    state: ViewerMediaState,
    itemId: string,
    fields: Record<string, string | null>,
): void {
    if (!state.options.canSend()) {
        return;
    }
    // Keys only (streamId/textTrackId), never values; the item id is hashed.
    for (const key of Object.keys(fields)) {
        logPreferenceSend(itemId, key);
    }
    state.options.socket.send({
        itemId,
        roomId: state.options.getRoomId(),
        type: 'viewer:media:preferences',
        ...fields,
    });
}

// The viewer's whole choice for one item, kept in localStorage so a server
// restart, a reload or a leave does not lose it (see media-choice-storage).
function persistChoice(state: ViewerMediaState, itemId: string): void {
    saveMediaChoice(state.options.getRoomId(), itemId, {
        audioTrackId: state.audioId.value,
        streamId: state.streamId.value,
        textTrackId:
            state.captionSelection.value.kind === 'track' ? state.captionSelection.value.id : null,
    });
}

function chooseStream(state: ViewerMediaState, id: string | null): void {
    const itemId = state.options.getItemId();
    if (!itemId) {
        return;
    }
    if (id !== null && !state.streams.value.some((stream) => stream.id === id)) {
        return;
    }
    state.streamId.value = id;
    sendPreferences(state, itemId, { streamId: id });
    persistChoice(state, itemId);
}

// Send the fields of `choice` that the server does not hold (`server`), so
// the presence entry matches the restored choice again.
function restoreToServer(state: ViewerMediaState, input: RestoreInput): void {
    const { choice, itemId, server } = input;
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
        sendPreferences(state, itemId, fields);
    }
}

function publishAudio(state: ViewerMediaState): void {
    const selected =
        state.audioId.value ?? state.audios.value.find((audio) => audio.isDefault)?.id ?? null;
    publishSwitchableAudio(state.audios.value, selected);
}

function chooseAudio(state: ViewerMediaState, id: string): void {
    const itemId = state.options.getItemId();
    if (!itemId) {
        return;
    }
    const choice = state.audios.value.find((audio) => audio.id === id);
    if (!choice || choice.src === null) {
        return;
    }
    state.audioId.value = id;
    sendPreferences(state, itemId, { audioTrackId: id });
    persistChoice(state, itemId);
    publishAudio(state);
}

function trackSelection(state: ViewerMediaState, label: string): CaptionSelection | null {
    const track = state.captions.value.find((entry) => entry.label === label) ?? null;
    if (!track) {
        return null;
    }
    state.devicePrefs.subtitlesEnabled = 'on';
    state.devicePrefs.subtitleLanguage = captionLanguageForTrack(track);
    return { id: track.id, kind: 'track' };
}

// Record a control-bar pick: a chosen track, captions off, or on with the
// viewer's preferred/default track. Only user picks land here, so this is
// the only place the device state changes; the player applying an item
// default stays silent.
function selectionForPick(state: ViewerMediaState, pick: CaptionPick): CaptionSelection | null {
    if (pick.kind === 'track') {
        return trackSelection(state, pick.label);
    }
    if (pick.kind === 'off') {
        state.devicePrefs.subtitlesEnabled = 'off';
        return CAPTIONS_OFF_SELECTION;
    }
    state.devicePrefs.subtitlesEnabled = 'on';
    return captionSelectionForDevice(
        'on',
        state.devicePrefs.subtitleLanguage,
        state.captions.value,
    );
}

function chooseCaption(state: ViewerMediaState, pick: CaptionPick): void {
    const itemId = state.options.getItemId();
    if (!itemId) {
        return;
    }
    const selection = selectionForPick(state, pick);
    if (selection === null) {
        return;
    }
    state.captionSelection.value = selection;
    // Off clears the per-item track (the wire cannot store "off"), so a
    // reload falls back to the device state instead of a stale track.
    if (pick.kind !== 'on') {
        sendPreferences(state, itemId, {
            textTrackId: selection.kind === 'track' ? selection.id : null,
        });
    }
    persistAndApply(state, itemId);
}

function persistAndApply(state: ViewerMediaState, itemId: string): void {
    persistChoice(state, itemId);
    applyCaptionToPlayer(state);
}

// Show the item's selection on the player-owned caption tracks. The v10
// wrapper adds the <track> elements for same-origin sources, so this only
// flips the showing/disabled mode and never touches the DOM: modes
// converge from both this call and the player's own watcher.
function applyCaptionToPlayer(state: ViewerMediaState): void {
    const media = state.options.getPlayer()?.getMediaElement() ?? null;
    if (!media || state.captions.value.length === 0) {
        return;
    }
    const wanted = captionLabelForSelection(state.captionSelection.value, state.captions.value);
    const managed = new Set(state.captions.value.map((track) => track.label));
    for (const track of media.textTracks) {
        if (track instanceof TextTrack && managed.has(track.label)) {
            track.mode = wanted !== null && track.label === wanted ? 'showing' : 'disabled';
        }
    }
}

function applyChoices(state: ViewerMediaState, choices: ItemMediaChoices | null): void {
    state.streams.value = choices?.streams ?? [];
    state.captions.value = choices?.captions ?? [];
    state.audios.value = choices?.audios ?? [];
}

function applyResolvedSelection(state: ViewerMediaState, pref: StoredMediaPreference | null): void {
    state.streamId.value =
        pref?.streamId && state.streams.value.some((stream) => stream.id === pref.streamId)
            ? pref.streamId
            : null;
    const storedTrack = pref?.textTrackId ?? null;
    state.captionSelection.value =
        storedTrack !== null && state.captions.value.some((track) => track.id === storedTrack)
            ? { id: storedTrack, kind: 'track' }
            : captionSelectionForDevice(
                  state.devicePrefs.subtitlesEnabled,
                  state.devicePrefs.subtitleLanguage,
                  state.captions.value,
              );
    state.audioId.value =
        pref?.audioTrackId && state.audios.value.some((audio) => audio.id === pref.audioTrackId)
            ? pref.audioTrackId
            : null;
}

function mergedPreference(
    state: ViewerMediaState,
    itemId: string | null,
): StoredMediaPreference | null {
    const serverPref = itemId ? (state.stored.get(itemId) ?? null) : null;
    const savedPref = itemId ? loadMediaChoice(state.options.getRoomId(), itemId) : null;
    const pref = mergePreference(serverPref, savedPref);
    // Fields the server does not hold (after a restart the presence entry is
    // gone, or a field was never sent) go back to the server from the saved copy.
    if (itemId && pref !== null) {
        restoreToServer(state, { choice: pref, itemId, server: serverPref });
    }
    return pref;
}

// Resolve the current item against the last snapshot: choices plus the
// stored preference when it names a choice that still exists; otherwise
// the default (and the player keeps whatever it is already showing).
// Publish the switchable audio list and the effective selection to the
// skin menu (the stored choice when it still exists, else the default).
function resolveCurrent(state: ViewerMediaState): void {
    const itemId = state.options.getItemId();
    const choices = itemId ? (state.choicesByItem.get(itemId) ?? null) : null;
    applyChoices(state, choices);
    publishUnavailableCaptions(choices?.unavailableCaptions ?? []);
    // The skin matches its audio tracks by label, so it only needs the
    // current item's auto-dubbed labels, not the full audio list.
    setAutoDubbedAudioLabels(autoDubbedLabelSet(choices?.audios ?? []));
    const pref = mergedPreference(state, itemId);
    applyResolvedSelection(state, pref);
    publishAudio(state);
    applyCaptionToPlayer(state);
}

function addItemChoices(state: ViewerMediaState, raw: unknown): void {
    const record =
        typeof raw === 'object' && raw !== null ? (raw as Record<string, unknown>) : null;
    const id = record && typeof record.id === 'string' ? record.id : null;
    if (!id) {
        return;
    }
    const parsed = parseItemMediaChoices(raw);
    state.choicesByItem.set(id, {
        audios: parsed.audios,
        captions: parsed.captions,
        streams: parsed.streams,
        unavailableCaptions: parsed.unavailableCaptions,
    });
}

function onSnapshot(state: ViewerMediaState, message: WireMessage): void {
    const frame = unwrapPayload(message);
    state.stored = parseOwnPreferences(frame, state.options.getSelfUid());
    state.choicesByItem.clear();
    const { playlist } = frame;
    if (Array.isArray(playlist)) {
        for (const raw of playlist) {
            addItemChoices(state, raw);
        }
    }
    resolveCurrent(state);
}

function createPreferencesApi(state: ViewerMediaState) {
    const { preferredAudioSrc, preferredSrc } = preferredSources(state);
    return {
        audioId: state.audioId,
        audios: state.audios,
        captionSelection: state.captionSelection,
        captions: state.captions,
        chooseAudio: (id: string) => chooseAudio(state, id),
        chooseCaption: (pick: CaptionPick) => chooseCaption(state, pick),
        chooseStream: (id: string | null) => chooseStream(state, id),
        onPlayerReady: () => applyCaptionToPlayer(state),
        preferredAudioSrc,
        preferredSrc,
        streamId: state.streamId,
        streams: state.streams,
    };
}

function startWatching(state: ViewerMediaState): void {
    const stopWatch = watch(
        () => state.options.getItemId(),
        () => resolveCurrent(state),
    );
    const offSnapshot = state.options.socket.on('room:snapshot', (message) => {
        onSnapshot(state, message);
    });
    registerAudioChooser((id) => chooseAudio(state, id));
    registerCaptionPicker((pick) => chooseCaption(state, pick));
    onUnmounted(() => {
        stopWatch();
        offSnapshot();
        registerAudioChooser(null);
        registerCaptionPicker(null);
    });
}

export function useViewerMediaPreferences(options: ViewerMediaPreferencesOptions) {
    const state = createState(options);
    startWatching(state);
    return createPreferencesApi(state);
}

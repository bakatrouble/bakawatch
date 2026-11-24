// Per-viewer stream/caption choices. Parses the snapshot item
// extras (`mediaStreams`/`textTracks`) for the whole playlist plus the
// viewer's own stored preferences (`participants[self].preferences`), sends
// viewer:media:preferences {itemId, streamId?, textTrackId?} on change
// (`null` clears a key), and applies caption tracks to the player element
// directly so captions never remount the player. The chosen non-default
// stream surfaces as `preferredSrc` for the page to feed the player.
import { computed, onUnmounted, ref, watch } from 'vue';
import type { RoomPlayerApi } from '../components/player/RoomPlayer.vue';
import { publishSwitchableAudio, registerAudioChooser } from '../player/audio-choices';
import { autoDubbedLabelSet, setAutoDubbedAudioLabels } from '../player/auto-tracks';
import { publishUnavailableCaptions } from '../player/caption-choices';
import {
    type AudioChoice,
    type CaptionChoice,
    parseItemMediaChoices,
    parseOwnPreferences,
    type StoredMediaPreference,
    type StreamChoice,
} from '../player/media-choices';
import type { RoomSocket, WireMessage } from '../realtime/ws';
import { logPreferenceSend } from '../telemetry/events';
import { unwrapPayload } from './usePlaylist';

export interface ViewerMediaPreferencesOptions {
    socket: RoomSocket;
    getRoomId: () => string;
    getItemId: () => string | null;
    getSelfUid: () => string | null;
    getPlayer: () => RoomPlayerApi | null;
    // Preference writes are room mutations; guests are not allowed to mutate.
    canSend: () => boolean;
}

export function useViewerMediaPreferences(options: ViewerMediaPreferencesOptions) {
    const streams = ref<StreamChoice[]>([]);
    const captions = ref<CaptionChoice[]>([]);
    const audios = ref<AudioChoice[]>([]);
    // Null means the default: default stream, server-default captions and audio.
    const streamId = ref<string | null>(null);
    const captionId = ref<string | null>(null);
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

    // A chosen non-default audio rendition with its own source (Jellyfin:
    // a per-track master) plays that source. It takes precedence over the
    // stream choice, since each such source already carries its audio.
    const preferredAudioSrc = computed<string | null>(() => {
        if (audioId.value === null) {
            return null;
        }
        const choice = audios.value.find((audio) => audio.id === audioId.value);
        return choice && !choice.isDefault && choice.src !== null ? choice.src : null;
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
        publishAudio();
    }

    function chooseCaption(id: string | null): void {
        const itemId = options.getItemId();
        if (!itemId) {
            return;
        }
        if (id !== null && !captions.value.some((track) => track.id === id)) {
            return;
        }
        captionId.value = id;
        send(itemId, { textTrackId: id });
        applyCaptionToPlayer();
    }

    // Show the stored choice (or the server default when none is stored) on
    // the player-owned caption tracks. The v10 wrapper adds the <track>
    // elements for same-origin sources, so this only flips the
    // showing/disabled mode and never touches the DOM: modes converge from
    // both this call and the player's own watcher.
    function applyCaptionToPlayer(): void {
        const media = options.getPlayer()?.getMediaElement() ?? null;
        if (!media || captions.value.length === 0) {
            return;
        }
        const wanted =
            captionId.value !== null
                ? (captions.value.find((track) => track.id === captionId.value)?.label ?? null)
                : (captions.value.find((track) => track.isDefault)?.label ?? null);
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
        const pref = itemId ? (stored.get(itemId) ?? null) : null;
        streamId.value =
            pref?.streamId && streams.value.some((stream) => stream.id === pref.streamId)
                ? pref.streamId
                : null;
        captionId.value =
            pref?.textTrackId && captions.value.some((track) => track.id === pref.textTrackId)
                ? pref.textTrackId
                : null;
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
    onUnmounted(() => {
        stopWatch();
        offSnapshot();
        registerAudioChooser(null);
    });

    return {
        streams,
        captions,
        audios,
        streamId,
        captionId,
        audioId,
        preferredSrc,
        preferredAudioSrc,
        chooseStream,
        chooseCaption,
        chooseAudio,
        onPlayerReady: applyCaptionToPlayer,
    };
}

export type ViewerMediaPreferences = ReturnType<typeof useViewerMediaPreferences>;

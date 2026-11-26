<script setup lang="ts">
    // Room stage area: the current item's player, the join password prompt
    // while the room is locked, and the empty-stage card otherwise. The page
    // owns the socket and the senders; this pane renders and forwards the
    // player's events.
    import { ref } from 'vue';
    import type { PlaylistSnapshotItem } from '../../composables/usePlaylist';
    import type { CaptionSelection } from '../../player/caption-selection';
    import type { CaptionChoice, StreamChoice } from '../../player/media-choices';
    import type { SponsorMark } from '../../player/sponsorblock';
    import type { RemotePointerView } from '../../stores/room-pointers';
    import type { RoomPlayerApi } from '../player/RoomPlayer.vue';
    import RoomPlayer from '../player/RoomPlayer.vue';
    import JoinPasswordPrompt from './JoinPasswordPrompt.vue';
    import RoomStage from './RoomStage.vue';
    import RoomStageEmpty from './RoomStageEmpty.vue';

    const props = defineProps<{
        /** The current item's playable URL; empty keeps the empty-stage card. */
        currentSrc: string;
        /** The source actually loaded (a preferred stream or audio track may win). */
        src: string;
        useHls: boolean;
        item?: PlaylistSnapshotItem | null;
        /** The stage placeholder's name (may come from the shell playlist). */
        name: string;
        sponsorMarks?: SponsorMark[];
        playbackRate: number;
        roomId?: string | null;
        youtubeIframe?: boolean;
        /** Another viewer's live scrub, as player overlay text. */
        remoteSeeker?: string | null;
        remotePointers?: RemotePointerView[];
        advanceOnEnded?: string | null;
        streams?: StreamChoice[];
        captions?: CaptionChoice[];
        streamId?: string | null;
        caption: CaptionSelection;
        needsPassword: boolean;
        passwordInvalid: boolean;
        /** Narrow screens: the shifted stage is out of reach while the panel is open. */
        inert: boolean;
    }>();

    const emit = defineEmits<{
        (e: 'submit', password: string): void;
        (e: 'ready'): void;
        (e: 'local-play'): void;
        (e: 'local-pause'): void;
        (e: 'local-seek', positionSec: number): void;
        (e: 'local-seek-progress', positionSec: number): void;
        (e: 'local-ended', itemId: string): void;
        (e: 'presence-change'): void;
        (e: 'seek-preview', active: boolean, targetMs: number | null): void;
        (e: 'cursor-point', active: boolean, x?: number, y?: number): void;
        (e: 'stream-change', id: string | null): void;
        (e: 'item-error', itemId: string, message: string): void;
        (e: 'item-duration', itemId: string, secs: number): void;
        (e: 'item-title', itemId: string, title: string): void;
    }>();

    const player = ref<RoomPlayerApi | null>(null);

    // Multi-argument player events keep their payloads when forwarded.
    function onSeekPreview(active: boolean, targetMs: number | null): void {
        emit('seek-preview', active, targetMs);
    }

    function onCursorPoint(active: boolean, x?: number, y?: number): void {
        emit('cursor-point', active, x, y);
    }

    // The page's playback correction and presence reporters address the player
    // through this handle.
    defineExpose({
        getPlayer: (): RoomPlayerApi | null => player.value,
    });
</script>

<template>
    <div class="room-main" :inert="props.inert">
        <room-stage
            :get-media-element="() => player?.getMediaElement() ?? null"
            :item-id="item?.id ?? null"
        >
            <join-password-prompt
                v-if="needsPassword"
                :invalid="passwordInvalid"
                @submit="emit('submit', $event)"
            />
            <template v-else>
                <room-player
                    v-if="currentSrc !== ''"
                    ref="player"
                    class="size-full min-h-0"
                    :src="src"
                    :use-hls="useHls"
                    :mime-type="item?.mimeType ?? null"
                    :chapters="item?.chapters ?? []"
                    :sponsor-marks="sponsorMarks"
                    :playback-rate="playbackRate"
                    :room-id="roomId"
                    :youtube-iframe="youtubeIframe"
                    :source-url="item?.sourceUrl ?? ''"
                    :remote-seeker="remoteSeeker"
                    :remote-pointers="remotePointers"
                    :item-id="item?.id ?? null"
                    :advance-on-ended="advanceOnEnded"
                    :streams="streams"
                    :captions="captions"
                    :stream-id="streamId"
                    :caption="caption"
                    @ready="emit('ready')"
                    @stream-change="emit('stream-change', $event)"
                    @local-play="emit('local-play')"
                    @local-pause="emit('local-pause')"
                    @local-seek="emit('local-seek', $event)"
                    @local-seek-progress="emit('local-seek-progress', $event)"
                    @local-ended="emit('local-ended', $event)"
                    @presence-change="emit('presence-change')"
                    @seek-preview="onSeekPreview"
                    @cursor-point="onCursorPoint"
                    @item-error="(itemId, message) => emit('item-error', itemId, message)"
                    @item-duration="(itemId, secs) => emit('item-duration', itemId, secs)"
                    @item-title="(itemId, title) => emit('item-title', itemId, title)"
                />
                <room-stage-empty v-else :name="name" :item="item ?? null" />
            </template>
        </room-stage>
    </div>
</template>

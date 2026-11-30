// Room player media events: maps the Video.js element's events onto the
// room's local-* / presence emits, using the echo guard, seek lockout and
// buffering state kept by useRoomPlayerSync.

import { useRoomToast } from '@bakawatch/shared/composables/useRoomToast.ts';
import { reportUiError } from '@bakawatch/shared/telemetry/ui-error.ts';
import { type Ref, watch } from 'vue';
import { mediaSnapshot, playerLog } from '../../playerLog';
import { scrubbing } from '../../scrubbing';
import { dismissPlayerError } from '../skin/usePlayerSkin';
import type { VideoJsPlayerApi } from '../video/VideoJsPlayer.vue';
import type { RoomPlayerEmits } from './room-player-types';
import type { RoomPlayerSync } from './useRoomPlayerSync';

const RESOLVING_TOAST_ID = 'room-resolving';

interface RoomPlayerMediaEventsOptions {
    sync: RoomPlayerSync;
    emit: RoomPlayerEmits;
    player: () => VideoJsPlayerApi | null;
    // The device's saved volume and mute, applied on every load.
    volume: { apply: () => void };
    // Set when the browser refused autoplay even muted.
    autoplayBlocked: Ref<boolean>;
    // The current item's id when a next item exists, else null.
    advanceOnEnded: () => string | null;
    // The current item's id, for the item write-backs.
    itemId: () => string | null;
}

export function useRoomPlayerMediaEvents(options: RoomPlayerMediaEventsOptions) {
    const { sync, emit, volume, autoplayBlocked } = options;
    const toasts = useRoomToast();

    // Whether the media element of this player has a source attached. A fresh
    // element on its way to the item's stream has none yet (its `currentSrc`
    // is empty); its events say nothing about the viewer until it does. A
    // provider without a media element (the YouTube iframe) has nothing to
    // attach and always counts as attached.
    function sourceAttached(): boolean {
        const media = sync.mediaElement();
        return media === null || media.currentSrc !== '';
    }

    function onReady(): void {
        volume.apply();
        emit('ready');
    }

    function onPlay(): void {
        const echo = sync.takeEcho('play');
        autoplayBlocked.value = false;
        playerLog('local', 'play', { echo, ...mediaSnapshot(sync.mediaElement()) });
        if (!echo) {
            emit('local-play');
        }
        sync.logTransition('play', sync.readTimeSec());
        emit('presence-change');
    }

    function onPause(): void {
        const echo = sync.takeEcho('pause');
        playerLog('local', 'pause', { echo, ...mediaSnapshot(sync.mediaElement()) });
        // After `ended` the pause is already reported by onEnded (with the end
        // position); a second bare pause would only double-send. A pause from
        // an element with no source attached yet is not a viewer action either:
        // the queue advanced onto a lazy item and its player mounts before the
        // stream attaches, so reporting it would pause the room before the new
        // item can start.
        if (!echo && sync.mediaElement()?.ended !== true && sourceAttached()) {
            emit('local-pause');
        }
        sync.logTransition('pause', sync.readTimeSec());
        emit('presence-change');
    }

    function onSeeked(): void {
        // Only the final position of a viewer's own seek is reported. A seek
        // applied from the room is marked when it is applied and is not reported.
        if (!sync.consumeRemoteSeek()) {
            if (scrubbing.value) {
                sync.markScrubSeek();
            } else {
                sync.guardSeeks();
                emit('local-seek', sync.readTimeSec());
            }
        }
        emit('presence-change');
        sync.scheduleSeekEnd();
    }

    // The scrub ended: report the final position once, if the scrub moved it.
    watch(scrubbing, (active) => {
        if (active || !sync.isScrubSeekPending()) {
            return;
        }
        sync.clearScrubSeek();
        // Not gated by the remote lockout: remote seeks are marked when applied, so
        // this is always the viewer's own seek and must reach the room.
        sync.guardSeeks();
        emit('local-seek', sync.readTimeSec());
    });

    function onSeeking(): void {
        const now = Date.now();
        // Report the viewer's seek while it is in progress (throttled), so the room
        // follows the scrub. Seeks applied from the room are skipped.
        if (!sync.isRemoteSeekPending() && sync.takeSeekProgressSlot(now)) {
            emit('local-seek-progress', sync.readTimeSec());
        }
        if (!sync.takeSeekPreviewSlot(now)) {
            return;
        }
        emit('seek-preview', true, Math.max(0, Math.round(sync.readTimeSec() * 1000)));
    }

    function onWaiting(): void {
        sync.noteStall();
    }

    function onStalled(): void {
        sync.noteStall();
    }

    function onPlaying(): void {
        if (sync.isBuffering()) {
            sync.logTransition('loading-end', sync.readTimeSec());
        }
        sync.setBuffering(false);
        clearRecoveredError();
        emit('presence-change');
    }

    function onCanplay(): void {
        if (sync.isBuffering()) {
            sync.logTransition('loading-end', sync.readTimeSec());
        }
        sync.setBuffering(false);
        clearRecoveredError();
        emit('presence-change');
        // The room's drift correction skips a stalled element, so a freshly
        // loaded source (a switched audio rendition) gets its position and play
        // state once it can play, not while it is still loading.
        emit('ready');
        reportDuration();
    }

    // Item write-backs: the element's duration once it is known and
    // finite (live streams report Infinity and are skipped).
    function reportDuration(): void {
        const itemId = options.itemId();
        const duration = sync.mediaElement()?.duration;
        if (
            itemId !== null &&
            typeof duration === 'number' &&
            Number.isFinite(duration) &&
            duration > 0
        ) {
            emit('item-duration', itemId, duration);
        }
    }

    function onLoadstart(): void {
        sync.logTransition('loading-start', sync.readTimeSec());
        sync.setBuffering(true);
        sync.setMediaError(null);
        clearResolving();
        volume.apply();
    }

    // The item's link expired and the server is re-resolving it. Not a playback
    // error: the viewer sees a "Resolving" toast, the engine's error dialog is
    // dismissed, and nothing is reported to the room. The toast clears when the
    // new source loads, or when the wait ends in an error.
    function onMediaResolving(): void {
        sync.setMediaError(null);
        dismissPlayerError(sync.mediaElement());
        toasts.progress(RESOLVING_TOAST_ID, {
            title: 'Resolving...',
            description: 'The link for this item expired. Getting a fresh one.',
        });
    }

    function clearResolving(): void {
        toasts.clearProgress(RESOLVING_TOAST_ID);
    }

    // Playback is running again on an element without an error: drop the
    // presence error and the engine's error dialog left by an earlier failed
    // load (a transient start error that recovered must not stay on screen).
    function clearRecoveredError(): void {
        clearResolving();
        const media = sync.mediaElement();
        if (!media || media.error !== null) {
            return;
        }
        sync.setMediaError(null);
        dismissPlayerError(media);
    }

    // Reached only after the source's own retry gave up (see useVideoSource).
    function onMediaError(): void {
        clearResolving();
        // The click-to-play prompt answers an autoplay refusal only. Over an
        // error dialog it would sit on top of the dialog, and a click cannot
        // fix a failed load, so the prompt is dropped here.
        autoplayBlocked.value = false;
        sync.setBuffering(false);
        sync.setMediaError(sync.describeError());
        reportUiError('player', sync.describeError());
        sync.logTransition('error', sync.readTimeSec(), sync.mediaElement()?.error?.code ?? 0);
        const itemId = options.itemId();
        if (itemId !== null) {
            emit('item-error', itemId, sync.describeError());
        }
        emit('presence-change');
    }

    function onEnded(): void {
        // The clip reached its end. With a next item queued the room advances
        // (`local-ended` for `playlist:advance` reason `ended`); otherwise the
        // end position plus the pause stop the room instead of replaying the
        // tail. Neither path is suppression-gated.
        const media = sync.mediaElement();
        const duration = media?.duration;
        const endSec =
            typeof duration === 'number' && Number.isFinite(duration) && duration > 0
                ? duration
                : sync.readTimeSec();
        playerLog('local', 'ended', { t: endSec, ...mediaSnapshot(media) });
        sync.logTransition('pause', endSec);
        const advanceOnEnded = options.advanceOnEnded();
        if (advanceOnEnded) {
            emit('local-ended', advanceOnEnded);
        } else {
            emit('local-seek', Math.max(0, endSec));
            emit('local-pause');
        }
        emit('presence-change');
    }

    // The browser refused autoplay even muted: show the click-to-play prompt
    // and nudge presence so the room shows the paused state.
    function onAutoplayBlocked(): void {
        playerLog('local', 'autoplay-blocked', mediaSnapshot(sync.mediaElement()));
        autoplayBlocked.value = true;
        emit('presence-change');
    }

    // Runs from the prompt's click, so the browser grants a user gesture:
    // unmute (the wrapper muted it) and play. The echo guard keeps the
    // resulting play event from being sent to the room as a viewer action.
    function resumeFromPrompt(): void {
        const handle = options.player();
        const media = sync.mediaElement();
        if (!handle || !media) {
            return;
        }
        // The saved volume and mute, not a forced unmute: a mute the viewer chose stays.
        volume.apply();
        sync.markEcho('play');
        try {
            handle.play();
        } catch {
            // Media mid-rebuild; the prompt stays until the next play succeeds.
        }
    }

    return {
        onReady,
        onPlay,
        onPause,
        onSeeked,
        onSeeking,
        onWaiting,
        onStalled,
        onPlaying,
        onCanplay,
        onLoadstart,
        onMediaError,
        onMediaResolving,
        onEnded,
        onAutoplayBlocked,
        resumeFromPrompt,
    };
}

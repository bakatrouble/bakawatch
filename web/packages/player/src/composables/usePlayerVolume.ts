// Player volume and mute per device. The saved state is applied to a player when
// it loads, and the viewer's changes to it are saved. Automatic mutes (the
// autoplay retry) are not saved. Only the player that was applied is listened to,
// so a fresh player's defaults are never saved before the saved state is applied.
// Works for the native media element and the YouTube adapter alike: both carry
// volume (0..1) and muted, and both dispatch volumechange on themselves.

import { useDevicePrefsStore } from '@bakawatch/shared/stores/device-prefs.ts';
import { onUnmounted } from 'vue';

import { consumeAutomaticMute } from '../automatic-mute';

interface VolumeTarget extends EventTarget {
    volume: number;
    muted: boolean;
}

export function usePlayerVolume(getTarget: () => VolumeTarget | null) {
    const prefs = useDevicePrefsStore();
    let listened: VolumeTarget | null = null;

    function onVolumeChange(): void {
        const target = listened;
        if (target === null || consumeAutomaticMute(target)) {
            return;
        }
        prefs.playerVolume = target.volume;
        prefs.playerMuted = target.muted;
    }

    /** Applies the saved volume and mute to the current player, and listens to it. */
    function apply(): void {
        const target = getTarget();
        if (target === null) {
            return;
        }
        if (target !== listened) {
            listened?.removeEventListener('volumechange', onVolumeChange);
            // The element's own events: a shadow-root media element does not
            // reach window listeners.
            target.addEventListener('volumechange', onVolumeChange);
            listened = target;
        }
        target.volume = prefs.playerVolume;
        target.muted = prefs.playerMuted;
    }

    onUnmounted(() => listened?.removeEventListener('volumechange', onVolumeChange));

    return { apply };
}

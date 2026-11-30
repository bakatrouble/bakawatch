// Transient player-skin feedback: the status announcer's message and the
// flashing indicator object (playback, seek, volume, status).
import { onBeforeUnmount, ref } from 'vue';

import type { SkinIndicatorState } from './SkinIndicator.vue';

export type SkinFeedbackEmits = (
    e: 'poke' | 'toggle-controls' | 'hide-controls' | 'toggle-fullscreen',
) => void;

function volumeLevel(volume: number, muted: boolean): 'off' | 'low' | 'high' {
    if (muted || volume === 0) {
        return 'off';
    }
    return volume < 0.5 ? 'low' : 'high';
}

export function useSkinFeedback() {
    const announceMessage = ref('');
    const indicator = ref<SkinIndicatorState | null>(null);
    let indicatorTimer: number | null = null;
    let announceTimer: number | null = null;

    function announce(message: string): void {
        announceMessage.value = '';
        if (announceTimer !== null) {
            window.clearTimeout(announceTimer);
        }
        announceTimer = window.setTimeout(() => {
            announceMessage.value = message;
            announceTimer = null;
        }, 30);
    }

    function flash(next: SkinIndicatorState): void {
        indicator.value = { ...next, key: Date.now() };
        if (indicatorTimer !== null) {
            window.clearTimeout(indicatorTimer);
        }
        indicatorTimer = window.setTimeout(() => {
            indicator.value = null;
            indicatorTimer = null;
        }, 1000);
    }

    onBeforeUnmount(() => {
        if (indicatorTimer !== null) {
            window.clearTimeout(indicatorTimer);
        }
        if (announceTimer !== null) {
            window.clearTimeout(announceTimer);
        }
    });

    return { announce, announceMessage, flash, indicator, volumeLevel };
}

export type SkinFeedback = ReturnType<typeof useSkinFeedback>;

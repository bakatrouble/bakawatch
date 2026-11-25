// Transient player-skin feedback: the status announcer's message and the
// flashing indicator object (playback, seek, volume, status).
import { onBeforeUnmount, ref } from 'vue';
import type { SkinIndicatorState } from './SkinIndicator.vue';

export interface SkinFeedbackEmits {
    (e: 'poke'): void;
    (e: 'toggle-controls'): void;
    (e: 'hide-controls'): void;
    (e: 'toggle-fullscreen'): void;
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

    function volumeLevel(volume: number, muted: boolean): 'off' | 'low' | 'high' {
        if (muted || volume === 0) {
            return 'off';
        }
        return volume < 0.5 ? 'low' : 'high';
    }

    onBeforeUnmount(() => {
        if (indicatorTimer !== null) {
            window.clearTimeout(indicatorTimer);
        }
        if (announceTimer !== null) {
            window.clearTimeout(announceTimer);
        }
    });

    return { announceMessage, indicator, announce, flash, volumeLevel };
}

export type SkinFeedback = ReturnType<typeof useSkinFeedback>;

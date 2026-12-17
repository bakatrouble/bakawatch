// The YouTube player mode of the room settings form. The form holds three values (on, off,
// server default); the room holds true, false or null. These map one to the other.

import type { YoutubeIframeOverride } from '../composables/useRoomSecurity';

export type YoutubeDraft = 'on' | 'off' | 'default';

export function toYoutubeDraft(override: YoutubeIframeOverride): 'on' | 'off' | 'default' {
    if (override === true) {
        return 'on';
    }
    if (override === false) {
        return 'off';
    }
    return 'default';
}

export function youtubeOverride(value: 'on' | 'off' | 'default'): boolean | null {
    if (value === 'on') {
        return true;
    }
    if (value === 'off') {
        return false;
    }
    return null;
}

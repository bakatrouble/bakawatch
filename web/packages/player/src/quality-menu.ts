// The stream list and quality pick for the settings menu. The engine's
// rendition list comes from the loaded master, which for a per-quality
// ladder (one master per quality) holds a single rendition; the player
// provides the room's stream choices instead, and a pick is reported back
// as a stream change the room persists.
import { type ComputedRef, type InjectionKey, computed, inject, provide } from 'vue';

import type { StreamChoice } from './media-choices';

export interface QualityMenuState {
    // True when the streams are a per-quality ladder (see
    // separateStreamSources): the menu lists them and picks load their src.
    separate: boolean;
    streams: readonly StreamChoice[];
    streamId: string | null;
    pick: (id: string | null) => void;
}

const QUALITY_MENU: InjectionKey<ComputedRef<QualityMenuState>> = Symbol('qualityMenu');

export function provideQualityMenu(state: () => QualityMenuState): void {
    provide(QUALITY_MENU, computed(state));
}

export function useQualityMenu(): ComputedRef<QualityMenuState> {
    return inject(
        QUALITY_MENU,
        computed(() => ({ separate: false, streams: [], streamId: null, pick: () => {} })),
    );
}

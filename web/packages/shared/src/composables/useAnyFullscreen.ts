import { useEventListener } from '@vueuse/core';
import { type Ref, onMounted, ref } from 'vue';

// True while any element of the document is fullscreen, so a fixed layer can move into the
// fullscreen element (the body is not drawn then). vueuse's useFullscreen follows one target
// element only, which is why this tracks the document instead.
export function useAnyFullscreen(): Ref<boolean> {
    const active = ref(false);
    const sync = (): void => {
        active.value = document.fullscreenElement !== null;
    };
    onMounted(sync);
    useEventListener(document, 'fullscreenchange', sync);
    return active;
}

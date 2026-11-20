// Sizes a settings popup to its active panel and keeps it centred on its anchor inside the
// player. The previous size is restored before the new one is set, so the width/height
// transition runs between the two sizes whenever the panel changes.
import { type Ref, watch } from 'vue';
import { fitInsidePlayer } from './fitInsidePlayer';

export function usePopupSize(
    popupRef: Ref<HTMLElement | null>,
    contentRef: Ref<HTMLElement | null>,
) {
    function fitPopup(): void {
        const pop = popupRef.value;
        if (!pop) {
            return;
        }
        // offsetWidth/offsetHeight are layout sizes: they ignore the enter-animation scale.
        const before = { width: pop.offsetWidth, height: pop.offsetHeight };
        pop.style.width = 'auto';
        pop.style.height = 'auto';
        const next = { width: pop.offsetWidth, height: pop.offsetHeight };
        if (before.width > 0) {
            pop.style.width = `${before.width}px`;
            pop.style.height = `${before.height}px`;
            void pop.offsetHeight;
        }
        pop.style.width = `${next.width}px`;
        pop.style.height = `${next.height}px`;
        fitInsidePlayer(pop, true);
    }

    let observer: ResizeObserver | null = null;
    watch(contentRef, (el) => {
        observer?.disconnect();
        observer = null;
        if (el) {
            observer = new ResizeObserver(() => fitPopup());
            observer.observe(el);
        }
    });
}

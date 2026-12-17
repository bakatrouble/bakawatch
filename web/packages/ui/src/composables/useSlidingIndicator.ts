// The sliding highlight under the active item of a tab list or a toggle group: one box that
// glides to the active trigger. TabsList and ToggleGroup pass their selectors, transition and
// how to measure the box; the observers, reduced-motion check and first-placement rule are here.
import { usePreferredReducedMotion } from '@vueuse/core';
import { nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';

export interface SlidingIndicatorOptions {
    /** data-slot of the triggers. */
    triggerSlot: string;
    /** data-state value of the active trigger. */
    activeState: string;
    /** Whether the sliding box is in use. */
    enabled: () => boolean;
    /** The transition between two positions; the first placement has none. */
    transition: string;
    /** The box's style over the active trigger, given the transition to use. */
    measure: (active: HTMLElement, root: HTMLElement, transition: string) => Record<string, string>;
    /** Changes that re-place the box at once, without a slide. */
    resetOn: () => unknown;
}

const HIDDEN = { opacity: '0' };

function resolveListEl(node: unknown): HTMLElement | null {
    if (!node) {
        return null;
    }
    if (node instanceof HTMLElement) {
        return node;
    }
    // reka-ui may expose a component instance with $el
    const el = (node as { $el?: unknown }).$el;
    return el instanceof HTMLElement ? el : null;
}

export function useSlidingIndicator(options: SlidingIndicatorOptions) {
    const listEl = ref<HTMLElement | null>(null);
    const indicatorStyle = ref<Record<string, string>>({ ...HIDDEN });
    const reducedMotion = usePreferredReducedMotion();
    const triggers = `[data-slot="${options.triggerSlot}"]`;
    const activeTrigger = `${triggers}[data-state="${options.activeState}"]`;
    let ro: ResizeObserver | null = null;
    let mo: MutationObserver | null = null;
    let firstPosition = true;

    function motionSafeTransition(): string {
        return reducedMotion.value === 'reduce' || firstPosition ? 'none' : options.transition;
    }

    function update(): void {
        const root = listEl.value;
        if (!root || !options.enabled()) {
            return;
        }
        const active = root.querySelector<HTMLElement>(activeTrigger);
        if (!active) {
            indicatorStyle.value = { ...HIDDEN };
            return;
        }
        // The measure callback uses layout offsets, not getBoundingClientRect: rects include
        // ancestor transforms (a dialog's zoom-in), and no observer re-measures after that ends.
        indicatorStyle.value = options.measure(active, root, motionSafeTransition());
        firstPosition = false;
    }

    function observeTriggers(root: HTMLElement): void {
        root.querySelectorAll(triggers).forEach((el) => {
            ro?.observe(el);
        });
    }

    function unbind(): void {
        ro?.disconnect();
        mo?.disconnect();
        ro = null;
        mo = null;
    }

    function bind(): void {
        const root = listEl.value;
        if (!root || !options.enabled()) {
            return;
        }
        unbind();
        ro = new ResizeObserver(() => update());
        ro.observe(root);
        observeTriggers(root);
        mo = new MutationObserver((mutations) => {
            // Re-observe new triggers without treating parent re-renders as first paint.
            if (mutations.some((mutation) => mutation.type === 'childList')) {
                observeTriggers(root);
            }
            void nextTick().then(update);
        });
        mo.observe(root, {
            attributeFilter: ['data-state'],
            attributes: true,
            childList: true,
            subtree: true,
        });
        update();
    }

    onMounted(() => {
        void nextTick().then(() => {
            // reka-ui component ref may resolve a tick later
            if (listEl.value) {
                bind();
            } else {
                requestAnimationFrame(() => bind());
            }
        });
    });

    onBeforeUnmount(unbind);

    watch(
        () => options.enabled(),
        (on) => {
            firstPosition = true;
            if (on) {
                void nextTick().then(bind);
            } else {
                unbind();
                indicatorStyle.value = { ...HIDDEN };
            }
        },
    );

    watch(options.resetOn, () => {
        firstPosition = true;
        void nextTick().then(update);
    });

    return {
        indicatorStyle,
        setListRef: (node: unknown) => {
            listEl.value = resolveListEl(node);
        },
    };
}

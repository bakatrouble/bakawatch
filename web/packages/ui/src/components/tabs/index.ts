export { default as UiTabs } from './UiTabs.vue';
export { default as TabsContent } from './TabsContent.vue';
export { default as TabsList } from './TabsList.vue';
export { default as TabsTrigger } from './TabsTrigger.vue';

// Re-export variant API from the sibling file (kept separate to avoid the
// Component.vue <-> index.ts circular import that broke dev SSR for Card).
export {
    type TabsListVariants,
    type TabsTriggerVariants,
    tabsListVariants,
    tabsTriggerVariants,
} from './tabs.variants.ts';

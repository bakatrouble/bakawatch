export { default as UiToggle } from './UiToggle.vue';

// Re-export variant API from the sibling file (kept separate to avoid the
// Component.vue <-> index.ts circular import that broke dev SSR for Card).
export { type ToggleVariants, toggleVariants } from './toggle.variants.ts';

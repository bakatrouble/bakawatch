export { default as UiSkeleton } from './UiSkeleton.vue';
export { default as SkeletonGroup } from './SkeletonGroup.vue';
export { default as SkeletonLoader } from './SkeletonLoader.vue';
export { default as SkeletonText } from './SkeletonText.vue';

// Re-export variant API from the sibling file (kept separate to avoid the
// SkeletonLoader.vue <-> index.ts circular import that broke dev SSR).
export { type SkeletonLoaderVariants, skeletonLoaderVariants } from './skeleton.variants.ts';

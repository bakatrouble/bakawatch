export { default as UiAvatar } from './UiAvatar.vue';
export { default as AvatarFallback } from './AvatarFallback.vue';
export { default as AvatarGroup } from './AvatarGroup.vue';
export { default as AvatarImage } from './AvatarImage.vue';

// Re-export variant API from the sibling file (kept separate to avoid the
// Avatar.vue <-> index.ts circular import that broke dev SSR).
export {
    type AvatarFallbackVariants,
    type AvatarVariants,
    avatarFallbackVariants,
    avatarVariants,
} from './avatar.variants.ts';

import { type VariantProps, cva } from 'class-variance-authority';

/**
 * Variant definitions live in their own file (rather than inline in the
 * SFC) so `SkeletonLoader.vue` can import them without the cva runtime
 * coupling that breaks SSR when several `<SkeletonLoader>` instances
 * render before the module graph fully resolves. Sibling pattern to
 * `card/card.variants.ts`.
 */
export const skeletonLoaderVariants = cva('animate-pulse rounded bg-muted', {
    defaultVariants: {
        variant: 'text',
    },
    variants: {
        variant: {
            actions: '',
            article: '',
            avatar: 'size-12 rounded-full',
            'avatar-large': 'size-16 rounded-full',
            'avatar-small': 'size-8 rounded-full',
            badge: 'h-6 w-16 rounded-full',
            button: 'h-10 w-24 rounded-md',
            'button-icon': 'size-10 rounded-md',
            card: '',
            'card-avatar': '',
            chip: 'h-8 w-24 rounded-full',
            'chip-icon': 'size-8 rounded-full',
            'date-picker': 'h-10 w-full',
            heading: 'h-6 w-3/4',
            'heading-medium': 'h-5 w-1/2',
            'heading-small': 'h-4 w-1/3',
            image: 'aspect-video w-full rounded-lg',
            'image-large': 'h-64 w-full rounded-lg',
            'image-small': 'size-32 rounded-lg',
            'list-item': 'h-16 w-full',
            'list-item-three-line': 'h-24 w-full',
            'list-item-two-line': 'h-20 w-full',
            tab: 'h-8 w-24 rounded-md',
            table: 'h-4 w-full',
            'table-row': 'h-12 w-full',
            text: 'h-4 w-full',
        },
    },
});

export type SkeletonLoaderVariants = VariantProps<typeof skeletonLoaderVariants>;

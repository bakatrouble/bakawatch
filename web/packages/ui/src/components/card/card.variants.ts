import { type VariantProps, cva } from 'class-variance-authority';

/**
 * Variant definitions live in their own file (rather than the package
 * `index.ts`) so `Card.vue` can `import { cardVariants } from './card.variants.ts'`
 * without creating a circular dependency back through the index. The circular
 * form caused intermittent `$setup.cardVariants is not a function` errors
 * during dev SSR when several `<Card>` instances rendered in a v-for before
 * the module graph had fully resolved.
 */
export const cardVariants = cva(
    'rounded-xl border frosted text-card-foreground shadow-sm transition-colors duration-150',
    {
        defaultVariants: {
            variant: 'default',
        },
        variants: {
            variant: {
                default: 'border-border',
                elevated: 'border-transparent shadow-md hover:shadow-md',
                ghost: 'border-transparent shadow-none hover:bg-muted/50',
                outline: 'border-2',
            },
        },
    },
);

export type CardVariants = VariantProps<typeof cardVariants>;

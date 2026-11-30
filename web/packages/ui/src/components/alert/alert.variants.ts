import type { VariantProps } from 'class-variance-authority';
import { cva } from 'class-variance-authority';

/**
 * Variant definitions live in their own file (rather than the package
 * `index.ts`) so `Alert.vue` can `import { alertVariants } from
 * './alert.variants.ts'` without creating a circular dependency through the
 * index. See card.variants.ts for the same pattern + the SSR symptom that
 * motivated the split.
 *
 * Layout: composition children (svg + AlertTitle + AlertDescription) are
 * direct descendants of the root so `[&>svg]` absolute positioning works.
 */
export const alertVariants = cva(
    'relative w-full rounded-lg border p-4 text-sm [&>svg]:absolute [&>svg]:top-4 [&>svg]:left-4 [&>svg]:size-4 [&>svg]:text-foreground [&>svg+div]:translate-y-[-3px] [&>svg~*]:pl-7',
    {
        variants: {
            variant: {
                default: 'border-border bg-background text-foreground',
                destructive:
                    'border-destructive/20 bg-destructive/5 text-destructive [&>svg]:text-destructive',
            },
        },
        defaultVariants: {
            variant: 'default',
        },
    },
);

export type AlertVariants = VariantProps<typeof alertVariants>;

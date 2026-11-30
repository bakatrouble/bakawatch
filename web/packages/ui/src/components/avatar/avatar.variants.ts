import { type VariantProps, cva } from 'class-variance-authority';

/**
 * Variant definitions live in their own file (rather than the package
 * `index.ts` or inline in the SFC) so `Avatar.vue` / `AvatarFallback.vue`
 * can `import { avatarVariants } from './avatar.variants.ts'` without
 * creating a circular dependency back through the index. The circular
 * form caused intermittent `$setup.avatarVariants is not a function`
 * errors during dev SSR.
 */
export const avatarVariants = cva('relative flex shrink-0 overflow-hidden', {
    compoundVariants: [
        { class: 'bg-primary/20 text-primary', color: 'primary', variant: 'soft' },
        { class: 'bg-secondary/20 text-secondary-foreground', color: 'secondary', variant: 'soft' },
        { class: 'bg-destructive/20 text-destructive', color: 'destructive', variant: 'soft' },
        { class: 'bg-success/20 text-success', color: 'success', variant: 'soft' },
        { class: 'bg-warning/20 text-warning', color: 'warning', variant: 'soft' },
        { class: 'bg-info/20 text-info', color: 'info', variant: 'soft' },
        { class: 'bg-destructive/20 text-destructive', color: 'error', variant: 'soft' },
    ],
    defaultVariants: {
        color: 'default',
        rounded: 'default',
        size: 'default',
    },
    variants: {
        color: {
            default: '',
            destructive: 'text-destructive-foreground bg-destructive',
            error: 'bg-destructive text-white dark:text-black',
            info: 'bg-info text-white dark:text-black',
            muted: 'bg-muted text-muted-foreground',
            primary: 'bg-primary text-primary-foreground',
            secondary: 'bg-secondary text-secondary-foreground',
            success: 'bg-success text-white dark:text-black',
            warning: 'bg-warning text-black',
        },
        rounded: {
            '2xl': 'rounded-2xl',
            '3xl': 'rounded-3xl',
            default: 'rounded-full',
            full: 'rounded-full',
            lg: 'rounded-lg',
            md: 'rounded-md',
            none: 'rounded-none',
            sm: 'rounded-sm',
            xl: 'rounded-xl',
        },
        size: {
            '2xl': 'size-20',
            default: 'size-8',
            lg: 'size-12',
            sm: 'size-6',
            xl: 'size-16',
            xs: 'size-4',
        },
        variant: {
            default: '',
            outlined: 'border-2 border-current',
            soft: 'bg-opacity-20',
        },
    },
});

export type AvatarVariants = VariantProps<typeof avatarVariants>;

export const avatarFallbackVariants = cva(
    'flex size-full items-center justify-center rounded-full bg-muted font-medium',
    {
        defaultVariants: {
            color: 'default',
            size: 'default',
        },
        variants: {
            color: {
                default: '',
                destructive: 'text-destructive-foreground bg-destructive',
                error: 'bg-destructive text-white dark:text-black',
                info: 'bg-info text-white dark:text-black',
                muted: 'bg-muted text-muted-foreground',
                primary: 'bg-primary text-primary-foreground',
                secondary: 'bg-secondary text-secondary-foreground',
                success: 'bg-success text-white dark:text-black',
                warning: 'bg-warning text-black',
            },
            size: {
                '2xl': 'text-xl',
                default: 'text-sm',
                lg: 'text-base',
                sm: 'text-xs',
                xl: 'text-lg',
                xs: 'text-xs',
            },
        },
    },
);

export type AvatarFallbackVariants = VariantProps<typeof avatarFallbackVariants>;

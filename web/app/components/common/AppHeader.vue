<script setup lang="ts">
    // The one app header: the bakawatch brand and the account controls, with a
    // left and a right addon slot. The limited prop caps the content at the page
    // width; without it the bar runs full width, as the room page needs.
    import AccountControls from '../account/AccountControls.vue';
    import SiteBrand from './SiteBrand.vue';

    defineProps<{ limited?: boolean }>();
</script>

<template>
    <header class="app-header">
        <div class="app-header-inner" :class="{ 'app-header-limited': limited }">
            <site-brand class="app-header-brand" />
            <slot name="left" />
            <div class="app-header-controls">
                <slot name="right" />
                <nav class="app-header-account" aria-label="account" data-testid="account-nav">
                    <account-controls />
                </nav>
            </div>
        </div>
    </header>
</template>

<style scoped>
    @reference "../../style.css";

    .app-header-inner {
        @apply flex flex-wrap items-center gap-2 px-4 py-2;
    }

    /* The page bar: a fixed 3rem row, centred at the page width. */
    .app-header-limited {
        @apply mx-auto h-12 max-w-5xl justify-between px-4 py-0;
    }

    /* Phone: the brand first, the controls after it, the addons below in
       their own order; from sm up it is one row in DOM order. */
    .app-header-brand {
        @apply order-1 shrink-0 sm:order-none;
    }

    .app-header-controls {
        @apply order-2 ml-auto flex shrink-0 items-center gap-1.5 sm:order-none;
    }

    .app-header-account {
        @apply flex items-center gap-1 text-sm;
    }
</style>

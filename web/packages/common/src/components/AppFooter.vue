<script setup lang="ts">
// The one footer: the copyright with the build revision, the API docs and terms
// links, and a middle slot (the room's sheet pill). The room bar sits inside the
// room layout, so it takes no padding and no width cap; other pages get both.
import BuildRevision from './BuildRevision.vue';

defineProps<{ room?: boolean }>();

function openTerms(): void {
    window.open('https://www.youtube.com/watch?v=dQw4w9WgXcQ', '_blank');
}
</script>

<template>
    <footer class="app-footer" :class="room ? '' : 'app-footer-page'">
        <p class="app-footer-copy">&copy; 2026 bakatrouble<build-revision /></p>
        <slot />
        <nav class="app-footer-links" aria-label="footer">
            <router-link to="/docs/scalar/rest" class="hover:text-foreground">API docs</router-link>
            <!-- oxlint-disable-next-line vize/a11y/no-static-element-interactions -- Terms link opens a dialog; styled like the other footer links -->
            <span class="cursor-pointer hover:text-foreground" @click.prevent="openTerms">
                Terms and conditions
            </span>
        </nav>
    </footer>
</template>

<style scoped>
@reference "@bakawatch/ui/style.css";

.app-footer {
    @apply flex w-full shrink-0 items-center justify-between gap-2 whitespace-nowrap text-xs text-muted-foreground;
}

.app-footer-page {
    @apply mx-auto max-w-5xl px-4 py-3;
}

.app-footer-links {
    @apply flex items-center gap-3;
}
</style>

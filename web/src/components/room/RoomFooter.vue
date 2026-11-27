<script setup>
    import BuildRevision from '../common/BuildRevision.vue';

    const _window = window;
</script>

<template>
    <footer class="room-footer">
        <p>&copy; 2026 bakawatch <build-revision /></p>
        <slot />
        <nav class="row-3" aria-label="legal">
            <a
                href="#"
                class="hover:text-foreground"
                @click.prevent="
                    _window.open('https://www.youtube.com/watch?v=dQw4w9WgXcQ', '_blank')
                "
            >
                Terms and conditions
            </a>
        </nav>
    </footer>
</template>

<style scoped>
    @reference "../../style.css";

    /* One row: the copyright on the left, the slot (the sheet pill) in the middle,
       Terms and conditions on the right. */
    .room-footer {
        @apply flex w-full shrink-0 items-center justify-between gap-2 whitespace-nowrap text-xs text-muted-foreground;
    }
</style>

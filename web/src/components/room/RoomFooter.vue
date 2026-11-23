<script setup>
    const _window = window;
</script>

<template>
    <footer class="room-footer">
        <p>&copy; 2026 bakawatch</p>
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

    .room-footer {
        @apply flex shrink-0 flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground;
    }
</style>

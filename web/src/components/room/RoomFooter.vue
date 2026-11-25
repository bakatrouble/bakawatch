<script setup>
    const _window = window;
</script>

<template>
    <footer class="room-footer">
        <slot />
        <div class="room-footer-legal">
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
        </div>
    </footer>
</template>

<style scoped>
    @reference "../../style.css";

    .room-footer {
        @apply flex shrink-0 flex-col items-center gap-1 text-xs text-muted-foreground;
    }

    .room-footer-legal {
        @apply flex w-full flex-wrap items-center justify-between gap-2;
    }
</style>

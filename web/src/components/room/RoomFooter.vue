<template>
    <footer class="room-footer">
        <p>&copy; 2026 bakasync</p>
        <nav class="row-3" aria-label="legal">
            <router-link to="/imprint" class="hover:text-foreground">Imprint</router-link>
            <router-link to="/privacy" class="hover:text-foreground">Privacy</router-link>
            <router-link to="/terms" class="hover:text-foreground">Terms</router-link>
        </nav>
    </footer>
</template>

<style scoped>
    @reference "../../style.css";

    .room-footer {
        @apply flex shrink-0 flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground;
    }
</style>

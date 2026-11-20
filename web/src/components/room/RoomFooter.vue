<template>
    <footer
        class="flex shrink-0 flex-wrap items-center justify-between gap-2 text-xs text-muted-foreground"
    >
        <p>&copy; 2026 bakasync</p>
        <nav class="flex items-center gap-3" aria-label="legal">
            <router-link to="/imprint" class="hover:text-foreground">Imprint</router-link>
            <router-link to="/privacy" class="hover:text-foreground">Privacy</router-link>
            <router-link to="/terms" class="hover:text-foreground">Terms</router-link>
        </nav>
    </footer>
</template>

<script setup lang="ts">
    const props = defineProps<{ roomId: string; mediaUrl?: string | null }>();
</script>

<template>
    <main class="media-unsupported-view">
        <div class="media-unsupported-card">
            <h1 class="text-lg font-semibold text-foreground">Media URL not supported</h1>
            <p class="mt-2 text-sm text-muted-foreground">
                This room could not be created because the media URL is invalid or blocked. Use a
                public http(s) media link, or open an existing room without a new media seed.
            </p>
            <p class="mt-3 text-xs break-all text-muted-foreground">Room: {{ props.roomId }}</p>
            <p v-if="props.mediaUrl" class="mt-1 text-xs break-all text-muted-foreground">
                Media: {{ props.mediaUrl }}
            </p>
        </div>
    </main>
</template>

<style scoped>
    @reference "../../style.css";

    .media-unsupported-view {
        @apply flex min-h-screen items-center justify-center bg-background p-6 text-center;
    }

    .media-unsupported-card {
        @apply w-full max-w-lg rounded-2xl border border-border bg-card p-8 shadow-lg;
    }
</style>

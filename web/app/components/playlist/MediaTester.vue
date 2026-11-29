// Media tester block for the landing page: URL input + pre-flight check // via POST //
/api/media/check (real client, src/api/http/).
<script setup lang="ts">
    import { ref } from 'vue';
    import { Button as UiButton } from '@/components/ui/button';
    import { Input as UiInput } from '@/components/ui/input';
    import type { MediaCheckResult } from '../../api';
    import { useCheckMediaMutation } from '../../api/mutations';

    const url = ref('');
    const busy = ref(false);
    const error = ref('');
    const result = ref<MediaCheckResult | null>(null);
    const checkMediaMutation = useCheckMediaMutation();

    async function onCheck(): Promise<void> {
        busy.value = true;
        error.value = '';
        result.value = null;
        try {
            result.value = await checkMediaMutation.mutateAsync({ url: url.value });
        } catch (err) {
            error.value = err instanceof Error ? err.message : 'Check failed.';
        } finally {
            busy.value = false;
        }
    }
</script>

<template>
    <section aria-label="check a media url">
        <form class="media-tester-form" @submit.prevent="onCheck">
            <ui-input
                v-model="url"
                class="media-tester-input"
                type="url"
                placeholder="https://…"
                aria-label="media url"
            />
            <ui-button variant="secondary" type="submit" :disabled="busy">
                {{ busy ? 'Checking…' : 'Check' }}
            </ui-button>
        </form>
        <p class="mt-2 text-center text-sm text-muted-foreground">
            Paste a media URL to check if it can play and sync here.
        </p>
        <p v-if="error !== ''" class="mt-2 text-center text-sm text-red-400">{{ error }}</p>
        <div v-if="result" class="mt-2 text-center text-sm">
            <p v-if="result.playable">
                Playable: {{ result.title }}
                <span class="text-muted-foreground">({{ result.playbackMode }})</span>
            </p>
            <p v-else class="text-yellow-400">Not playable ({{ result.reason }})</p>
            <p v-if="result.message" class="text-muted-foreground">{{ result.message }}</p>
        </div>
    </section>
</template>

<style scoped>
    @reference "../../style.css";

    .media-tester-form {
        @apply flex items-center gap-1 rounded-2xl border border-border bg-black/40 p-2 shadow-lg;
    }

    .media-tester-input {
        @apply min-w-0 flex-1 border-0 bg-transparent px-0 text-base shadow-none;
    }
</style>

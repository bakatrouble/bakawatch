<script setup lang="ts">
    // Room settings: the SponsorBlock section (SYNC-259). The owner switches
    // SponsorBlock on or off for the room and picks Skip, Show only, or Off per
    // category. Every change is a PATCH; the snapshot that answers it updates the
    // list, so the section never guesses the stored state.
    import USelect from '@nuxt/ui/components/Select.vue';
    import USwitch from '@nuxt/ui/components/Switch.vue';
    import { computed } from 'vue';
    import type { RoomSecurityController } from '../../composables/useRoomSecurity';
    import {
        SPONSOR_CATEGORIES,
        SPONSOR_CATEGORY_LABELS,
        type SponsorMode,
        sponsorModeOf,
    } from '../../player/sponsorblock';

    const props = defineProps<{ controller: RoomSecurityController }>();

    const settings = computed(() => props.controller.sponsorBlock.value);
    const pending = computed(() => props.controller.settingsPending.value);

    const modeItems: Array<{ label: string; value: SponsorMode }> = [
        { label: 'Skip', value: 'skip' },
        { label: 'Show only', value: 'show' },
        { label: 'Off', value: 'off' },
    ];

    function categoryLabel(category: string): string {
        return SPONSOR_CATEGORY_LABELS[category] ?? category;
    }

    async function onToggle(enabled: boolean): Promise<void> {
        await props.controller.setSponsorBlock({ enabled });
    }

    async function onMode(category: string, value: unknown): Promise<void> {
        if (value === 'skip' || value === 'show' || value === 'off') {
            await props.controller.setSponsorBlock({ categories: { [category]: value } });
        }
    }
</script>

<template>
    <section class="mb-2 flex flex-col gap-2" aria-label="SponsorBlock">
        <div class="room-sponsor-head">
            <h2 class="text-sm font-semibold">SponsorBlock</h2>
        </div>
        <p class="text-xs text-muted-foreground">
            Segments from SponsorBlock are drawn on the seekbar. Skip is done by the room, so every
            viewer skips together. Owners and moderators can cancel or undo a skip.
        </p>
        <div class="row-2">
            <span class="text-xs text-muted-foreground" id="sponsorblock-enabled-label"
                >SponsorBlock in this room</span
            >
            <u-switch
                :model-value="settings.enabled"
                aria-labelledby="sponsorblock-enabled-label"
                :disabled="pending"
                @update:model-value="onToggle"
            />
        </div>
        <div
            v-for="category in SPONSOR_CATEGORIES"
            :key="category"
            class="row-2"
            :class="settings.enabled ? '' : 'opacity-60'"
        >
            <span :id="`sponsorblock-${category}-label`" class="text-xs text-muted-foreground">{{
                categoryLabel(category)
            }}</span>
            <u-select
                :model-value="sponsorModeOf(settings, category)"
                :items="modeItems"
                class="w-36"
                :placeholder="`${categoryLabel(category)} mode`"
                :aria-labelledby="`sponsorblock-${category}-label`"
                :disabled="pending"
                @update:model-value="(value: unknown) => onMode(category, value)"
            />
        </div>
    </section>
</template>

<style scoped>
    @reference "../../style.css";

    .room-sponsor-head {
        @apply flex items-center justify-between gap-2;
    }
</style>

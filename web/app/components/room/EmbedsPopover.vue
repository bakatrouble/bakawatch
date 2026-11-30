<script setup lang="ts">
    // Embeds popover on the sidebar tab row (icon trigger): open links for the room, and for
    // owners and co-hosts the control page as a QR code to scan on a phone.
    import { Check, Code as CodeIcon, Copy, ExternalLink } from '@lucide/vue';
    import QrCode from 'qrcode.vue';
    import { computed, ref } from 'vue';
    import { Button as UiButton } from '@/components/ui/button';
    import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover';
    import { controlUrlFor } from '../../composables/controlUrl';
    import { useCopiedFlag } from '../../composables/useCopiedFlag';
    import { useSession } from '../../composables/useSession';

    const props = defineProps<{ roomId: string; canMutate: boolean }>();

    const { session } = useSession();
    const { copied, set: setCopied } = useCopiedFlag();
    const copyFailed = ref(false);

    const playerUrl = computed(() => `${window.location.origin}/room/${props.roomId}/player`);
    const controlUrl = computed(() =>
        controlUrlFor(props.roomId, session.value.status === 'logged-in'),
    );

    async function copyControlUrl(): Promise<void> {
        copyFailed.value = false;
        try {
            await navigator.clipboard.writeText(controlUrl.value);
            setCopied(true);
        } catch {
            setCopied(false);
            copyFailed.value = true;
        }
    }
</script>

<template>
    <popover>
        <popover-trigger as-child>
            <ui-button
                type="button"
                variant="ghost"
                size="icon-sm"
                data-testid="sidebar-embeds"
                aria-label="Embeds"
                title="Embeds"
            >
                <code-icon class="size-4" aria-hidden="true" />
            </ui-button>
        </popover-trigger>
        <popover-content align="end" :side-offset="8" class="w-auto p-0">
            <div class="w-80 space-y-3 p-3 text-sm">
                <div>
                    <p
                        data-testid="embeds-popover-heading"
                        class="px-2 pb-1 text-xs text-muted-foreground"
                    >
                        Open in new window
                    </p>
                    <ul class="flex flex-col">
                        <li>
                            <span aria-disabled="true" class="embeds-popover-disabled">
                                <external-link class="size-3.5" aria-hidden="true" />
                                Room view
                            </span>
                        </li>
                        <li>
                            <a
                                :href="playerUrl"
                                target="_blank"
                                rel="noopener"
                                class="embeds-popover-link"
                            >
                                <external-link class="size-3.5" aria-hidden="true" />
                                Player embed
                            </a>
                        </li>
                        <li v-if="props.canMutate">
                            <a
                                :href="controlUrl"
                                target="_blank"
                                rel="noopener"
                                class="embeds-popover-link"
                            >
                                <external-link class="size-3.5" aria-hidden="true" />
                                Control embed
                            </a>
                        </li>
                    </ul>
                </div>
                <div v-if="props.canMutate" class="space-y-2 border-t border-border pt-3">
                    <div class="space-y-1 px-1">
                        <p class="font-medium text-foreground">Control remotely</p>
                        <p class="text-xs text-muted-foreground">
                            Scan this QR code on your phone to open the control embed and operate
                            playback from another device.
                        </p>
                    </div>
                    <div class="rounded-lg bg-white p-3">
                        <qr-code
                            :value="controlUrl"
                            render-as="svg"
                            :size="256"
                            level="M"
                            class="h-auto w-full"
                        />
                    </div>
                    <ui-button
                        type="button"
                        variant="outline"
                        class="w-full"
                        @click="copyControlUrl"
                    >
                        <check v-if="copied" class="size-3.5" aria-hidden="true" />
                        <copy v-else class="size-3.5" aria-hidden="true" />
                        {{ copied ? 'Copied' : 'Copy control URL' }}
                    </ui-button>
                    <p v-if="copyFailed" class="text-xs text-red-400">Copy failed.</p>
                </div>
            </div>
        </popover-content>
    </popover>
</template>

<style scoped>
    @reference "../../style.css";

    .embeds-popover-disabled {
        @apply flex items-center gap-2 rounded-md px-2 py-1.5 text-muted-foreground opacity-60;
    }

    .embeds-popover-link {
        @apply flex items-center gap-2 rounded-md px-2 py-1.5 text-foreground hover:bg-muted;
    }
</style>

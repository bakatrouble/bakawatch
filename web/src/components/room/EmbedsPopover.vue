<script setup lang="ts">
    // Embeds popover on the sidebar tab row (icon trigger): open links for the room, and for
    // owners and moderators the control page as a QR code to scan on a phone.
    import { CheckIcon, CodeXmlIcon, CopyIcon, ExternalLinkIcon } from '@lucide/vue';
    import UButton from '@nuxt/ui/components/Button.vue';
    import UPopover from '@nuxt/ui/components/Popover.vue';
    import QrCode from 'qrcode.vue';
    import { computed, ref } from 'vue';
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
    <u-popover :content="{ align: 'end', sideOffset: 8 }">
        <u-button
            type="button"
            color="neutral"
            variant="ghost"
            square
            size="sm"
            aria-label="Embeds"
            title="Embeds"
        >
            <code-xml-icon class="size-4" aria-hidden="true" />
        </u-button>
        <template #content>
            <div class="w-80 space-y-3 p-3 text-sm">
                <div>
                    <p class="px-2 pb-1 text-xs text-muted-foreground">Open in new window</p>
                    <ul class="flex flex-col">
                        <li>
                            <span aria-disabled="true" class="embeds-popover-disabled">
                                <external-link-icon class="size-3.5" aria-hidden="true" />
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
                                <external-link-icon class="size-3.5" aria-hidden="true" />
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
                                <external-link-icon class="size-3.5" aria-hidden="true" />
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
                    <u-button
                        type="button"
                        color="neutral"
                        variant="outline"
                        block
                        @click="copyControlUrl"
                    >
                        <check-icon v-if="copied" class="size-3.5" aria-hidden="true" />
                        <copy-icon v-else class="size-3.5" aria-hidden="true" />
                        {{ copied ? 'Copied' : 'Copy control URL' }}
                    </u-button>
                    <p v-if="copyFailed" class="text-xs text-red-400">Copy failed.</p>
                </div>
            </div>
        </template>
    </u-popover>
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

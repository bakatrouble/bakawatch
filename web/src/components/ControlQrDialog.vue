// Control-link QR dialog (PLAN §2.1): shows a QR code of the room's // /control URL so a phone can
open the remote. Rendered only for // owner/moderator identities (the room page gates it with v-if).
The URL // carries the anonymous `userId` + `userSecret` pair in the hash // (`#uid=&secret=`) for
anonymous owners/moderators; logged-in users get // the bare control URL (their session cookie
identifies them there). // The secret is only placed in the hash, never sent to the server.
<script setup lang="ts">
  import UButton from '@nuxt/ui/components/Button.vue'
  import UModal from '@nuxt/ui/components/Modal.vue'
  import QrCode from 'qrcode.vue'
  import { computed, ref } from 'vue'
  import { useSession } from '../composables/useSession'
  import { ensureAnonymousIdentity } from '../realtime/ws'

  const props = defineProps<{ roomId: string }>()

  const open = ref(false)
  const copied = ref(false)
  const copyFailed = ref(false)
  const { session } = useSession()

  // Identity comes from the same localStorage pair the room join flow uses
  // (web/src/realtime/ws.ts). ensureAnonymousIdentity only creates the pair
  // when missing; the room page already called it on mount for anonymous
  // users, so opening this dialog performs no new writes in practice.
  const controlUrl = computed(() => {
    const base = `${window.location.origin}/room/${props.roomId}/control`
    if (session.value.status === 'logged-in') {
      return base
    }
    const identity = ensureAnonymousIdentity()
    const params = new URLSearchParams({ uid: identity.uid, secret: identity.secret })
    return `${base}#${params.toString()}`
  })

  async function copyLink(): Promise<void> {
    copyFailed.value = false
    try {
      await navigator.clipboard.writeText(controlUrl.value)
      copied.value = true
    } catch {
      copied.value = false
      copyFailed.value = true
    }
  }
</script>

<template>
  <u-modal
    v-model:open="open"
    title="Control remotely"
    description="Scan this QR code on your phone to open the control page and operate playback from another device."
  >
    <template #default>
      <u-button type="button" color="neutral" variant="outline">Control QR</u-button>
    </template>
    <template #body>
      <div class="w-full rounded-lg bg-white p-3">
        <qr-code :value="controlUrl" render-as="svg" :size="288" level="M" class="h-auto w-full" />
      </div>
      <p class="truncate text-xs text-gray-500">{{ controlUrl }}</p>
      <p v-if="copyFailed" class="text-sm text-red-400">Copy failed — select the link above.</p>
    </template>
    <template #footer>
      <u-button type="button" color="neutral" variant="outline" @click="copyLink">
        {{ copied ? 'Copied' : 'Copy control URL' }}
      </u-button>
    </template>
  </u-modal>
</template>

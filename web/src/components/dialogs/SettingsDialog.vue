<script setup lang="ts">
    // Device-local settings (localStorage, never sent to the server). Mounted
    // once in App.vue and opened from the account menu or the anonymous gear.
    import UButton from '@nuxt/ui/components/Button.vue';
    import UModal from '@nuxt/ui/components/Modal.vue';
    import { storeToRefs } from 'pinia';
    import { computed, ref } from 'vue';
    import {
        type MobileRoomLayout,
        type PointerActivation,
        useDevicePrefsStore,
    } from '../../stores/device-prefs';
    import { useSettingsDialogStore } from '../../stores/settings-dialog';

    const settingsDialog = useSettingsDialogStore();
    const prefs = useDevicePrefsStore();
    const { mobileRoomLayout, ambientLight, pointerActivation, pointerKey, pointerSharing } =
        storeToRefs(prefs);

    const open = computed({
        get: () => settingsDialog.open,
        set: (value: boolean) => {
            if (value) {
                settingsDialog.show();
            } else {
                settingsDialog.close();
            }
        },
    });

    const layoutOptions: { value: MobileRoomLayout; label: string }[] = [
        { value: 'sheet', label: 'Bottom sheet' },
        { value: 'panel', label: 'Side panel' },
    ];

    const ambientOptions: { value: boolean; label: string }[] = [
        { value: true, label: 'On' },
        { value: false, label: 'Off' },
    ];

    // Shared pointer (SYNC-270): the hold that shows the pointer over the video.
    const activationOptions: { value: PointerActivation; label: string }[] = [
        { value: 'right', label: 'Right button' },
        { value: 'middle', label: 'Middle button' },
        { value: 'key', label: 'Key' },
    ];
    const capturingKey = ref(false);

    // The next key pressed becomes the pointer key (Escape keeps the current one).
    function captureKey(event: KeyboardEvent): void {
        event.preventDefault();
        window.removeEventListener('keydown', captureKey, true);
        capturingKey.value = false;
        if (event.code !== 'Escape') {
            prefs.setPointerKey(event.code);
        }
    }

    function startKeyCapture(): void {
        capturingKey.value = true;
        window.addEventListener('keydown', captureKey, true);
    }
</script>

<template>
    <u-modal v-model:open="open" title="Settings" description="Preferences kept on this device.">
        <template #body>
            <div class="flex flex-col gap-2">
                <fieldset class="m-0 flex flex-col gap-2 border-0 p-0">
                    <legend class="mb-1 text-sm font-medium text-foreground">
                        Mobile room layout
                    </legend>
                    <div class="flex flex-wrap gap-1.5">
                        <u-button
                            v-for="option in layoutOptions"
                            :key="option.value"
                            type="button"
                            color="neutral"
                            :variant="mobileRoomLayout === option.value ? 'subtle' : 'outline'"
                            size="sm"
                            :aria-pressed="mobileRoomLayout === option.value"
                            @click="prefs.setMobileRoomLayout(option.value)"
                        >
                            {{ option.label }}
                        </u-button>
                    </div>
                </fieldset>
                <p class="text-xs text-muted-foreground">
                    Bottom sheet: the sidebar opens under the video, which stays on top. Side panel:
                    the sidebar slides in from the right and pushes the video aside. Landscape
                    phones always use the side panel.
                </p>
                <fieldset class="m-0 flex flex-col gap-2 border-0 p-0">
                    <legend class="mb-1 text-sm font-medium text-foreground">Ambient light</legend>
                    <div class="flex flex-wrap gap-1.5">
                        <u-button
                            v-for="option in ambientOptions"
                            :key="option.label"
                            type="button"
                            color="neutral"
                            :variant="ambientLight === option.value ? 'subtle' : 'outline'"
                            size="sm"
                            :aria-pressed="ambientLight === option.value"
                            @click="prefs.setAmbientLight(option.value)"
                        >
                            {{ option.label }}
                        </u-button>
                    </div>
                </fieldset>
                <p class="text-xs text-muted-foreground">
                    Ambient light glows the page around the video, and softly in its letterbox bars,
                    with colors sampled from the picture. Off keeps the stage plain black.
                </p>
                <fieldset class="m-0 flex flex-col gap-2 border-0 p-0">
                    <legend class="mb-1 text-sm font-medium text-foreground">Shared pointer</legend>
                    <div class="flex flex-wrap gap-1.5">
                        <u-button
                            v-for="option in [
                                { value: true, label: 'Share' },
                                { value: false, label: 'Do not share' },
                            ]"
                            :key="option.label"
                            type="button"
                            color="neutral"
                            :variant="pointerSharing === option.value ? 'subtle' : 'outline'"
                            size="sm"
                            :aria-pressed="pointerSharing === option.value"
                            @click="prefs.setPointerSharing(option.value)"
                        >
                            {{ option.label }}
                        </u-button>
                    </div>
                    <div class="flex flex-wrap gap-1.5">
                        <u-button
                            v-for="option in activationOptions"
                            :key="option.value"
                            type="button"
                            color="neutral"
                            :variant="pointerActivation === option.value ? 'subtle' : 'outline'"
                            size="sm"
                            :aria-pressed="pointerActivation === option.value"
                            @click="prefs.setPointerActivation(option.value)"
                        >
                            {{ option.label }}
                        </u-button>
                        <u-button
                            v-if="pointerActivation === 'key'"
                            type="button"
                            color="neutral"
                            variant="outline"
                            size="sm"
                            @click="startKeyCapture"
                        >
                            {{ capturingKey ? 'Press a key (Esc cancels)' : `Key: ${pointerKey}` }}
                        </u-button>
                    </div>
                </fieldset>
                <p class="text-xs text-muted-foreground">
                    Hold the chosen button or key over the video to show your pointer to everyone in
                    the room. It never seeks. Touch devices and the YouTube player do not share.
                </p>
            </div>
        </template>
        <template #footer>
            <u-button
                type="button"
                color="neutral"
                variant="subtle"
                @click="settingsDialog.close()"
            >
                Done
            </u-button>
        </template>
    </u-modal>
</template>

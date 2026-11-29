<script setup lang="ts">
    // Device-local settings (localStorage, never sent to the server). Mounted
    // once in App.vue and opened from the account menu or the anonymous gear.
    import { storeToRefs } from 'pinia';
    import { computed, ref } from 'vue';
    import { Button as UiButton } from '@/components/ui/button';
    import {
        DialogContent,
        DialogDescription,
        DialogFooter,
        DialogHeader,
        DialogTitle,
        Dialog as UiDialog,
    } from '@/components/ui/dialog';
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

    // Shared pointer: the hold that shows the pointer over the video.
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
    <ui-dialog v-model:open="open">
        <dialog-content>
            <dialog-header>
                <dialog-title>Settings</dialog-title>
                <dialog-description>Preferences kept on this device.</dialog-description>
            </dialog-header>
            <div class="flex flex-col gap-2">
                <fieldset class="m-0 flex flex-col gap-2 border-0 p-0">
                    <legend class="mb-1 text-sm font-medium text-foreground">
                        Mobile room layout
                    </legend>
                    <div class="flex flex-wrap gap-1.5">
                        <ui-button
                            v-for="option in layoutOptions"
                            :key="option.value"
                            type="button"
                            :variant="mobileRoomLayout === option.value ? 'secondary' : 'outline'"
                            size="xs"
                            :aria-pressed="mobileRoomLayout === option.value"
                            @click="prefs.setMobileRoomLayout(option.value)"
                        >
                            {{ option.label }}
                        </ui-button>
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
                        <ui-button
                            v-for="option in ambientOptions"
                            :key="option.label"
                            type="button"
                            :variant="ambientLight === option.value ? 'secondary' : 'outline'"
                            size="xs"
                            :aria-pressed="ambientLight === option.value"
                            @click="prefs.setAmbientLight(option.value)"
                        >
                            {{ option.label }}
                        </ui-button>
                    </div>
                </fieldset>
                <p class="text-xs text-muted-foreground">
                    Ambient light glows the page around the video, and softly in its letterbox bars,
                    with colors sampled from the picture. Off keeps the stage plain black.
                </p>
                <fieldset class="m-0 flex flex-col gap-2 border-0 p-0">
                    <legend class="mb-1 text-sm font-medium text-foreground">Shared pointer</legend>
                    <div class="flex flex-wrap gap-1.5">
                        <ui-button
                            v-for="option in [
                                { value: true, label: 'Share' },
                                { value: false, label: 'Do not share' },
                            ]"
                            :key="option.label"
                            type="button"
                            :variant="pointerSharing === option.value ? 'secondary' : 'outline'"
                            size="xs"
                            :aria-pressed="pointerSharing === option.value"
                            @click="prefs.setPointerSharing(option.value)"
                        >
                            {{ option.label }}
                        </ui-button>
                    </div>
                    <div class="flex flex-wrap gap-1.5">
                        <ui-button
                            v-for="option in activationOptions"
                            :key="option.value"
                            type="button"
                            :variant="pointerActivation === option.value ? 'secondary' : 'outline'"
                            size="xs"
                            :aria-pressed="pointerActivation === option.value"
                            @click="prefs.setPointerActivation(option.value)"
                        >
                            {{ option.label }}
                        </ui-button>
                        <ui-button
                            v-if="pointerActivation === 'key'"
                            type="button"
                            variant="outline"
                            size="xs"
                            @click="startKeyCapture"
                        >
                            {{ capturingKey ? 'Press a key (Esc cancels)' : `Key: ${pointerKey}` }}
                        </ui-button>
                    </div>
                </fieldset>
                <p class="text-xs text-muted-foreground">
                    Hold the chosen button or key over the video to show your pointer to everyone in
                    the room. It never seeks. Touch devices and the YouTube player do not share.
                </p>
            </div>
            <dialog-footer>
                <ui-button type="button" variant="secondary" @click="settingsDialog.close()"
                    >Done</ui-button
                >
            </dialog-footer>
        </dialog-content>
    </ui-dialog>
</template>

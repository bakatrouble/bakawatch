<script setup lang="ts">
    // Device-local settings (localStorage, never sent to the server). Mounted
    // once in App.vue and opened from the account menu or the anonymous gear.
    import { storeToRefs } from 'pinia';
    import { computed, ref } from 'vue';
    import { Button as UiButton } from '@/components/ui/button';
    import { Checkbox } from '@/components/ui/checkbox';
    import {
        DialogContent,
        DialogDescription,
        DialogFooter,
        DialogHeader,
        DialogTitle,
        Dialog as UiDialog,
    } from '@/components/ui/dialog';
    import { Label as UiLabel } from '@/components/ui/label';
    import {
        SelectContent,
        SelectItem,
        SelectTrigger,
        SelectValue,
        Select as UiSelect,
    } from '@/components/ui/select';
    import { ToggleGroup, ToggleGroupItem } from '@/components/ui/toggle-group';
    import { useDevicePrefsStore } from '../../stores/device-prefs';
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
        <dialog-content data-testid="settings-dialog">
            <dialog-header>
                <dialog-title>Settings</dialog-title>
                <dialog-description>Preferences kept on this device.</dialog-description>
            </dialog-header>
            <div class="flex flex-col gap-2">
                <fieldset class="m-0 flex flex-col gap-2 border-0 p-0">
                    <legend class="mb-1 text-sm font-medium text-foreground">
                        Mobile room layout
                    </legend>
                    <toggle-group
                        v-model="mobileRoomLayout"
                        type="single"
                        variant="outline"
                        size="sm"
                    >
                        <toggle-group-item value="sheet" data-testid="settings-layout-sheet-option">
                            Bottom sheet
                        </toggle-group-item>
                        <toggle-group-item value="panel" data-testid="settings-layout-panel-option">
                            Side panel
                        </toggle-group-item>
                    </toggle-group>
                </fieldset>
                <fieldset
                    class="m-0 flex flex-col gap-2 border-0 p-0"
                    data-testid="settings-ambient-light-group"
                >
                    <legend class="mb-1 text-sm font-medium text-foreground">Ambient light</legend>
                    <div class="flex items-center gap-2">
                        <checkbox
                            id="ambient-light-enabled"
                            v-model="ambientLight"
                            data-testid="settings-ambient-light-enabled"
                        />
                        <ui-label for="ambient-light-enabled" class="text-sm font-normal">
                            Enabled
                        </ui-label>
                    </div>
                </fieldset>
                <fieldset
                    class="m-0 flex flex-col gap-2 border-0 p-0"
                    data-testid="settings-shared-pointer-group"
                >
                    <legend class="mb-1 text-sm font-medium text-foreground">Shared pointer</legend>
                    <div class="flex items-center gap-2">
                        <checkbox
                            id="shared-pointer-enabled"
                            v-model="pointerSharing"
                            data-testid="settings-shared-pointer-enabled"
                        />
                        <ui-label for="shared-pointer-enabled" class="text-sm font-normal">
                            Enabled
                        </ui-label>
                    </div>
                    <div class="flex flex-wrap items-center gap-1.5">
                        <ui-select v-model="pointerActivation">
                            <select-trigger
                                class="ml-auto w-40"
                                aria-label="Pointer button"
                                data-testid="settings-pointer-button"
                            >
                                <select-value />
                            </select-trigger>
                            <select-content>
                                <select-item
                                    value="right"
                                    data-testid="settings-pointer-option-right"
                                >
                                    Right button
                                </select-item>
                                <select-item
                                    value="middle"
                                    data-testid="settings-pointer-option-middle"
                                >
                                    Middle button
                                </select-item>
                                <select-item value="key" data-testid="settings-pointer-option-key">
                                    Key
                                </select-item>
                            </select-content>
                        </ui-select>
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
                <ui-button
                    type="button"
                    data-testid="settings-done"
                    @click="settingsDialog.close()"
                >
                    Done
                </ui-button>
            </dialog-footer>
        </dialog-content>
    </ui-dialog>
</template>

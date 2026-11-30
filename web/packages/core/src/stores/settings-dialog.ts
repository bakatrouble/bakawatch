// Settings dialog visibility (account-dialog pattern): the account menu and the
// anonymous gear call show(); the dialog mounted once in App.vue reads open.
import { defineStore } from 'pinia';
import { ref } from 'vue';

export const useSettingsDialogStore = defineStore('settingsDialog', () => {
    const open = ref(false);

    function show(): void {
        open.value = true;
    }

    function close(): void {
        open.value = false;
    }

    return { close, open, show };
});

// Account dialog visibility (MyRoomsDialog pattern): the header Profile
// item and the /account route entry call show(); the dialog mounted once
// in App.vue reads open. Closing only hides the dialog; routing is owned
// by the entry point that opened it.
import { defineStore } from 'pinia';
import { ref } from 'vue';

export const useAccountDialogStore = defineStore('accountDialog', () => {
    const open = ref(false);

    function show(): void {
        open.value = true;
    }

    function close(): void {
        open.value = false;
    }

    return { open, show, close };
});

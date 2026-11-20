// Which auth form the global AuthModal shows. Header buttons and the
// /login + /register routes open it; closing returns to normal browsing.
import { defineStore } from 'pinia';
import { ref } from 'vue';

export type AuthMode = 'login' | 'register';

export const useAuthModalStore = defineStore('authModal', () => {
    const open = ref(false);
    const mode = ref<AuthMode>('login');

    function openLogin(): void {
        mode.value = 'login';
        open.value = true;
    }

    function openRegister(): void {
        mode.value = 'register';
        open.value = true;
    }

    function close(): void {
        open.value = false;
    }

    function setMode(next: AuthMode): void {
        mode.value = next;
    }

    return { open, mode, openLogin, openRegister, close, setMode };
});

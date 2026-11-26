// Which auth form the global AuthModal shows, and where a successful login
// goes next. The auth guard opens the login form with the page the visitor
// asked for; header buttons open it without one. Closing clears the target.
import { defineStore } from 'pinia';
import { ref } from 'vue';

export type AuthMode = 'login' | 'register';

export const useAuthModalStore = defineStore('authModal', () => {
    const open = ref(false);
    const mode = ref<AuthMode>('login');
    const afterLogin = ref<string | null>(null);

    function openLogin(target?: string): void {
        mode.value = 'login';
        afterLogin.value = target ?? null;
        open.value = true;
    }

    function openRegister(): void {
        mode.value = 'register';
        afterLogin.value = null;
        open.value = true;
    }

    function close(): void {
        open.value = false;
        afterLogin.value = null;
    }

    function setMode(next: AuthMode): void {
        mode.value = next;
    }

    /** The page to go to after a successful login, cleared once read. */
    function takeAfterLogin(): string | null {
        const target = afterLogin.value;
        afterLogin.value = null;
        return target;
    }

    return { open, mode, openLogin, openRegister, close, setMode, takeAfterLogin };
});

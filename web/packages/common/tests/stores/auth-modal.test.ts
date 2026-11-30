import { createPinia, setActivePinia } from 'pinia';
import { beforeEach, describe, expect, it } from 'vitest';

import { useAuthModalStore } from '../../src/stores/auth-modal';

describe('useAuthModalStore', () => {
    beforeEach(() => {
        setActivePinia(createPinia());
    });

    it('hands the guarded page to the login once', () => {
        const store = useAuthModalStore();
        store.openLogin('/admin');
        expect(store.open).toBe(true);
        expect(store.mode).toBe('login');
        expect(store.takeAfterLogin()).toBe('/admin');
        expect(store.takeAfterLogin()).toBeNull();
    });

    it('a plain login from the header carries no target', () => {
        const store = useAuthModalStore();
        store.openLogin('/admin');
        store.close();
        store.openLogin();
        expect(store.takeAfterLogin()).toBeNull();
    });

    it('closing without logging in forgets the target', () => {
        const store = useAuthModalStore();
        store.openLogin('/account');
        store.close();
        expect(store.open).toBe(false);
        expect(store.takeAfterLogin()).toBeNull();
    });

    it('register never carries a target', () => {
        const store = useAuthModalStore();
        store.openLogin('/account');
        store.openRegister();
        expect(store.mode).toBe('register');
        expect(store.takeAfterLogin()).toBeNull();
    });
});

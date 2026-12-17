// @vitest-environment happy-dom
// UiPopover's persisted open flag: written as 'true' or 'false', restored on mount,
// and never written when persistence is off.
import { mount } from '@vue/test-utils';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

import UiPopover from '../../src/components/popover/UiPopover.vue';

const KEY = 'ui-popover-test';

beforeEach(() => {
    localStorage.clear();
});

afterEach(() => {
    localStorage.clear();
});

describe('UiPopover persistence', () => {
    it('writes the flag as true while open and false when closed', async () => {
        const wrapper = mount(UiPopover, { props: { open: false, persist: KEY } });
        await wrapper.setProps({ open: true });
        expect(localStorage.getItem(KEY)).toBe('true');
        await wrapper.setProps({ open: false });
        expect(localStorage.getItem(KEY)).toBe('false');
    });

    it('restores open on mount from a stored flag', () => {
        localStorage.setItem(KEY, 'true');
        const wrapper = mount(UiPopover, { props: { persist: KEY } });
        expect(wrapper.emitted('update:open')?.[0]).toEqual([true]);
    });

    it('does not restore a closed flag', () => {
        localStorage.setItem(KEY, 'false');
        const wrapper = mount(UiPopover, { props: { persist: KEY } });
        expect(wrapper.emitted('update:open')).toBeUndefined();
    });

    it('does not restore when nothing is stored', () => {
        const wrapper = mount(UiPopover, { props: { persist: KEY } });
        expect(wrapper.emitted('update:open')).toBeUndefined();
    });

    it('writes nothing when persistence is off', async () => {
        const wrapper = mount(UiPopover, { props: { open: false, persist: false } });
        await wrapper.setProps({ open: true });
        expect(localStorage.length).toBe(0);
    });

    it('does not write a placeholder key on mount', () => {
        mount(UiPopover, { props: { open: false, persist: KEY } });
        expect(localStorage.length).toBe(0);
    });
});

import { describe, expect, it } from 'vitest';

import { settingsMenuLayoutClasses } from '../../../src/components/skin/settingsMenuLayout';

// SkinSettingsMenu.vue applies these classes to its popover; the compact
// rules in that component's stylesheet target this class name.
describe('settingsMenuLayoutClasses', () => {
    it('adds the compact class when the player is narrower than 360 px', () => {
        expect(settingsMenuLayoutClasses(true)).toEqual(['skin-settings-menu-compact']);
    });

    it('adds no layout class in the default layout', () => {
        expect(settingsMenuLayoutClasses(false)).toEqual([]);
    });
});

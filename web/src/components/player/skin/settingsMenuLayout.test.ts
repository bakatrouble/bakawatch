import { describe, expect, it } from 'vitest';
import { SETTINGS_MENU_COMPACT_CLASS, settingsMenuLayoutClasses } from './settingsMenuLayout';

describe('settingsMenuLayoutClasses', () => {
    it('adds the compact class when the player is narrower than 360 px', () => {
        expect(settingsMenuLayoutClasses(true)).toEqual([SETTINGS_MENU_COMPACT_CLASS]);
    });

    it('adds no layout class in the default layout', () => {
        expect(settingsMenuLayoutClasses(false)).toEqual([]);
    });
});

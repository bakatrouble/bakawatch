// Layout classes for the settings popover. The compact class narrows the popover and tightens its
// rows for players narrower than 360 px (and for the extra-narrow band below 240 px, where
// SkinControlBar passes `compact` too); the default layout is unchanged.

const SETTINGS_MENU_COMPACT_CLASS = 'skin-settings-menu-compact';

export function settingsMenuLayoutClasses(compact: boolean): string[] {
    return compact ? [SETTINGS_MENU_COMPACT_CLASS] : [];
}

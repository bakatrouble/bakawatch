import { describe, expect, it } from 'vitest';
import { DEFAULT_MOBILE_ROOM_LAYOUT, parseMobileRoomLayout } from './device-prefs';

describe('parseMobileRoomLayout', () => {
    it('defaults to the bottom sheet when nothing is stored', () => {
        expect(parseMobileRoomLayout(null)).toBe('sheet');
        expect(DEFAULT_MOBILE_ROOM_LAYOUT).toBe('sheet');
    });

    it('reads the side panel choice back', () => {
        expect(parseMobileRoomLayout('panel')).toBe('panel');
    });

    it('treats a corrupt value as the default', () => {
        expect(parseMobileRoomLayout('')).toBe('sheet');
        expect(parseMobileRoomLayout('drawer')).toBe('sheet');
        expect(parseMobileRoomLayout('"panel"')).toBe('sheet');
    });
});

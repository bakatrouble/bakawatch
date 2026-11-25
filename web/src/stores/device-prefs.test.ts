import { describe, expect, it } from 'vitest';
import {
    DEFAULT_MOBILE_ROOM_LAYOUT,
    parseMobileRoomLayout,
    parseSubtitleEnabled,
    parseSubtitleLanguage,
} from './device-prefs';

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

describe('parseSubtitleEnabled', () => {
    it('keeps no stored choice when nothing is stored', () => {
        expect(parseSubtitleEnabled(null)).toBeNull();
    });

    it('reads on and off back', () => {
        expect(parseSubtitleEnabled('on')).toBe('on');
        expect(parseSubtitleEnabled('off')).toBe('off');
    });

    it('treats a corrupt value as no stored choice', () => {
        expect(parseSubtitleEnabled('')).toBeNull();
        expect(parseSubtitleEnabled('true')).toBeNull();
        expect(parseSubtitleEnabled('"off"')).toBeNull();
        expect(parseSubtitleEnabled('OFF')).toBeNull();
    });
});

describe('parseSubtitleLanguage', () => {
    it('keeps no stored choice when nothing is stored', () => {
        expect(parseSubtitleLanguage(null)).toBeNull();
    });

    it('trims a stored tag or label', () => {
        expect(parseSubtitleLanguage('es')).toBe('es');
        expect(parseSubtitleLanguage(' pt-BR ')).toBe('pt-BR');
        expect(parseSubtitleLanguage('English')).toBe('English');
    });

    it('treats an empty or oversized value as no stored choice', () => {
        expect(parseSubtitleLanguage('')).toBeNull();
        expect(parseSubtitleLanguage('   ')).toBeNull();
        expect(parseSubtitleLanguage('x'.repeat(65))).toBeNull();
        expect(parseSubtitleLanguage('x'.repeat(64))).toBe('x'.repeat(64));
    });
});

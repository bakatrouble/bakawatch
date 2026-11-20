import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
    DEFAULT_SUBTITLE_STYLE,
    loadSubtitleStyle,
    parseSubtitleStyle,
    resetSubtitleStyle,
    SUBTITLE_STYLE_KEY,
    type SubtitleStyle,
    saveSubtitleStyle,
    serializeSubtitleStyle,
    subtitleOverlayStyle,
    subtitleStyle,
} from './subtitle-style';

function memoryStorage(initial: Record<string, string> = {}): Storage {
    const store = new Map(Object.entries(initial));
    return {
        get length() {
            return store.size;
        },
        key: (index: number) => [...store.keys()][index] ?? null,
        getItem: (key: string) => store.get(key) ?? null,
        setItem: (key: string, value: string) => {
            store.set(key, value);
        },
        removeItem: (key: string) => {
            store.delete(key);
        },
        clear: () => {
            store.clear();
        },
    };
}

describe('parseSubtitleStyle', () => {
    it('returns defaults for empty input', () => {
        expect(parseSubtitleStyle(undefined)).toEqual(DEFAULT_SUBTITLE_STYLE);
        expect(parseSubtitleStyle(null)).toEqual(DEFAULT_SUBTITLE_STYLE);
        expect(parseSubtitleStyle('nope')).toEqual(DEFAULT_SUBTITLE_STYLE);
        expect(parseSubtitleStyle({})).toEqual(DEFAULT_SUBTITLE_STYLE);
    });

    it('returns defaults for malformed fields', () => {
        expect(
            parseSubtitleStyle({
                font: 'comic-sans',
                sizePercent: 'big',
                background: 'red',
                backgroundOpacity: Number.NaN,
                align: 'justify',
            }),
        ).toEqual(DEFAULT_SUBTITLE_STYLE);
    });

    it('clamps out-of-range numbers to the valid range', () => {
        expect(parseSubtitleStyle({ sizePercent: 500, backgroundOpacity: -20 })).toMatchObject({
            sizePercent: 200,
            backgroundOpacity: 0,
        });
        expect(parseSubtitleStyle({ sizePercent: 10, backgroundOpacity: 1000 })).toMatchObject({
            sizePercent: 50,
            backgroundOpacity: 100,
        });
    });

    it('snaps sizePercent to steps of 10', () => {
        expect(parseSubtitleStyle({ sizePercent: 104 })).toMatchObject({
            sizePercent: 100,
        });
        expect(parseSubtitleStyle({ sizePercent: 155 })).toMatchObject({
            sizePercent: 160,
        });
    });

    it('rejects unknown fonts and alignments but keeps valid fields', () => {
        expect(
            parseSubtitleStyle({ font: 'papyrus', align: 'justify', sizePercent: 120 }),
        ).toMatchObject({
            font: DEFAULT_SUBTITLE_STYLE.font,
            align: DEFAULT_SUBTITLE_STYLE.align,
            sizePercent: 120,
        });
    });

    it('rejects non-hex backgrounds', () => {
        expect(parseSubtitleStyle({ background: '#fff' })).toMatchObject({
            background: DEFAULT_SUBTITLE_STYLE.background,
        });
        expect(parseSubtitleStyle({ background: '#gggggg' })).toMatchObject({
            background: DEFAULT_SUBTITLE_STYLE.background,
        });
        expect(parseSubtitleStyle({ background: '#123456' })).toMatchObject({
            background: '#123456',
        });
    });

    it('accepts a fully valid object', () => {
        const valid: SubtitleStyle = {
            font: 'mono',
            sizePercent: 150,
            color: '#fedcba',
            background: '#112233',
            backgroundOpacity: 40,
            align: 'left',
        };
        expect(parseSubtitleStyle(valid)).toEqual(valid);
    });
});

describe('serializeSubtitleStyle', () => {
    it('round-trips through parse', () => {
        const style: SubtitleStyle = {
            font: 'serif',
            sizePercent: 80,
            color: '#101010',
            background: '#a1b2c3',
            backgroundOpacity: 10,
            align: 'right',
        };
        expect(parseSubtitleStyle(JSON.parse(serializeSubtitleStyle(style)))).toEqual(style);
    });
});

describe('localStorage persistence', () => {
    beforeEach(() => {
        vi.unstubAllGlobals();
        resetSubtitleStyle();
    });

    it('loads defaults when nothing is stored', () => {
        vi.stubGlobal('localStorage', memoryStorage());
        expect(loadSubtitleStyle()).toEqual(DEFAULT_SUBTITLE_STYLE);
    });

    it('loads stored values and ignores malformed JSON', () => {
        const stored = memoryStorage({
            [SUBTITLE_STYLE_KEY]:
                '{"font":"mono","sizePercent":150,"color":"#ffffff","background":"#112233","backgroundOpacity":40,"align":"left"}',
        });
        vi.stubGlobal('localStorage', stored);
        expect(loadSubtitleStyle()).toMatchObject({ font: 'mono', sizePercent: 150 });
        stored.setItem(SUBTITLE_STYLE_KEY, 'not json{');
        expect(loadSubtitleStyle()).toEqual(DEFAULT_SUBTITLE_STYLE);
    });

    it('saves on every shared-state change', async () => {
        const storage = memoryStorage();
        vi.stubGlobal('localStorage', storage);
        subtitleStyle.value = {
            ...DEFAULT_SUBTITLE_STYLE,
            font: 'serif',
            sizePercent: 120,
        };
        await Promise.resolve();
        await new Promise((resolve) => setTimeout(resolve, 0));
        const saved = storage.getItem(SUBTITLE_STYLE_KEY);
        expect(saved).toContain('"serif"');
        expect(loadSubtitleStyle()).toMatchObject({ font: 'serif', sizePercent: 120 });
    });

    it('survives missing storage (private mode)', () => {
        vi.stubGlobal('localStorage', undefined);
        expect(loadSubtitleStyle()).toEqual(DEFAULT_SUBTITLE_STYLE);
        expect(() => saveSubtitleStyle({ ...DEFAULT_SUBTITLE_STYLE, font: 'mono' })).not.toThrow();
    });
});

describe('subtitleOverlayStyle', () => {
    it('maps fonts to family stacks', () => {
        expect(
            subtitleOverlayStyle({ ...DEFAULT_SUBTITLE_STYLE, font: 'sans' }).fontFamily,
        ).toContain('ui-sans-serif');
        expect(
            subtitleOverlayStyle({ ...DEFAULT_SUBTITLE_STYLE, font: 'serif' }).fontFamily,
        ).toContain('Georgia');
        expect(
            subtitleOverlayStyle({ ...DEFAULT_SUBTITLE_STYLE, font: 'mono' }).fontFamily,
        ).toContain('ui-monospace');
    });

    it('scales the font size from sizePercent', () => {
        expect(subtitleOverlayStyle({ ...DEFAULT_SUBTITLE_STYLE, sizePercent: 100 }).fontSize).toBe(
            'calc(1.125rem * 1)',
        );
        expect(subtitleOverlayStyle({ ...DEFAULT_SUBTITLE_STYLE, sizePercent: 150 }).fontSize).toBe(
            'calc(1.125rem * 1.5)',
        );
    });

    it('applies the background hex with opacity', () => {
        expect(
            subtitleOverlayStyle({
                ...DEFAULT_SUBTITLE_STYLE,
                background: '#112233',
                backgroundOpacity: 75,
            }).backgroundColor,
        ).toBe('rgba(17, 34, 51, 0.75)');
        expect(
            subtitleOverlayStyle({
                ...DEFAULT_SUBTITLE_STYLE,
                backgroundOpacity: 0,
            }).backgroundColor,
        ).toBe('rgba(0, 0, 0, 0)');
    });

    it('maps alignment to text-align and the text colour', () => {
        const left = subtitleOverlayStyle({ ...DEFAULT_SUBTITLE_STYLE, align: 'left' });
        expect(left.textAlign).toBe('left');
        expect(left.color).toBe('#ffffff');
        expect(subtitleOverlayStyle({ ...DEFAULT_SUBTITLE_STYLE }).textAlign).toBe('center');
        expect(subtitleOverlayStyle({ ...DEFAULT_SUBTITLE_STYLE, color: '#ff0000' }).color).toBe(
            '#ff0000',
        );
    });

    it('rejects a non-hex text colour', () => {
        expect(parseSubtitleStyle({ color: 'red' }).color).toBe(DEFAULT_SUBTITLE_STYLE.color);
    });
});

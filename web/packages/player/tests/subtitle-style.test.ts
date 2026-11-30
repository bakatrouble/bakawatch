import { afterEach, describe, expect, it, vi } from 'vitest';

// Storage key and defaults as the player ships them. The module is loaded
// fresh per case, so the load path (parse on import) and the save path
// (watch on the shared ref) are both exercised through the public state.
const KEY = 'bakawatch.subtitleStyle';

const DEFAULTS = {
    font: 'sans',
    sizePercent: 100,
    color: '#ffffff',
    background: '#000000bf',
    align: 'center',
} as const;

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

// Loads the module as if the page had just started with `stored` in localStorage.
async function loadModule(stored: string | null = null) {
    vi.resetModules();
    const storage = memoryStorage(stored === null ? {} : { [KEY]: stored });
    vi.stubGlobal('localStorage', storage);
    const mod = await import('../src/subtitle-style');
    return { mod, storage };
}

// The watch saves on the next scheduler tick.
async function flush(): Promise<void> {
    await new Promise((resolve) => setTimeout(resolve, 0));
}

function stored(storage: Storage): unknown {
    const raw = storage.getItem(KEY);
    return raw === null ? null : JSON.parse(raw);
}

afterEach(() => {
    vi.unstubAllGlobals();
});

describe('loading the stored style', () => {
    it('starts from the defaults when nothing is stored', async () => {
        const { mod } = await loadModule();
        expect(mod.subtitleStyle.value).toEqual(DEFAULTS);
    });

    it('falls back to the defaults for JSON that is not a style object', async () => {
        for (const raw of ['null', '"nope"', '7', '[]', '{}', 'not json{']) {
            const { mod } = await loadModule(raw);
            expect(mod.subtitleStyle.value).toEqual(DEFAULTS);
        }
    });

    it('returns defaults for malformed fields', async () => {
        const { mod } = await loadModule(
            JSON.stringify({
                font: 'comic-sans',
                sizePercent: 'big',
                background: 'red',
                align: 'justify',
            }),
        );
        expect(mod.subtitleStyle.value).toEqual(DEFAULTS);
    });

    it('clamps out-of-range sizes to the valid range', async () => {
        const high = await loadModule(JSON.stringify({ sizePercent: 500 }));
        expect(high.mod.subtitleStyle.value.sizePercent).toBe(200);
        const low = await loadModule(JSON.stringify({ sizePercent: 10 }));
        expect(low.mod.subtitleStyle.value.sizePercent).toBe(50);
    });

    it('drops the retired backgroundOpacity field from stored styles', async () => {
        const { mod } = await loadModule(
            JSON.stringify({ background: '#123456', backgroundOpacity: 40 }),
        );
        expect(mod.subtitleStyle.value).toEqual({ ...DEFAULTS, background: '#123456' });
    });

    it('snaps sizePercent to steps of 10', async () => {
        const down = await loadModule(JSON.stringify({ sizePercent: 104 }));
        expect(down.mod.subtitleStyle.value.sizePercent).toBe(100);
        const up = await loadModule(JSON.stringify({ sizePercent: 155 }));
        expect(up.mod.subtitleStyle.value.sizePercent).toBe(160);
    });

    it('rejects unknown fonts and alignments but keeps valid fields', async () => {
        const { mod } = await loadModule(
            JSON.stringify({ font: 'papyrus', align: 'justify', sizePercent: 120 }),
        );
        expect(mod.subtitleStyle.value).toMatchObject({
            font: 'sans',
            align: 'center',
            sizePercent: 120,
        });
    });

    it('rejects non-hex colours and keeps valid hex ones', async () => {
        const short = await loadModule(JSON.stringify({ background: '#fff' }));
        expect(short.mod.subtitleStyle.value.background).toBe('#000000bf');
        const bad = await loadModule(JSON.stringify({ background: '#gggggg', color: 'red' }));
        expect(bad.mod.subtitleStyle.value).toMatchObject({
            background: '#000000bf',
            color: '#ffffff',
        });
        const valid = await loadModule(JSON.stringify({ background: '#123456' }));
        expect(valid.mod.subtitleStyle.value.background).toBe('#123456');
        const withAlpha = await loadModule(JSON.stringify({ background: '#11223380' }));
        expect(withAlpha.mod.subtitleStyle.value.background).toBe('#11223380');
    });

    it('keeps a fully valid stored style unchanged', async () => {
        const valid = {
            font: 'mono',
            sizePercent: 150,
            color: '#fedcba',
            background: '#112233',
            align: 'left',
        };
        const { mod } = await loadModule(JSON.stringify(valid));
        expect(mod.subtitleStyle.value).toEqual(valid);
    });
});

describe('saving the style', () => {
    it('writes every change as the six-field style object', async () => {
        const { mod, storage } = await loadModule();
        mod.subtitleStyle.value = { ...DEFAULTS, font: 'serif', sizePercent: 120 };
        await flush();
        expect(stored(storage)).toEqual({ ...DEFAULTS, font: 'serif', sizePercent: 120 });
    });

    it('loads back exactly what was saved', async () => {
        const first = await loadModule();
        first.mod.subtitleStyle.value = {
            font: 'serif',
            sizePercent: 80,
            color: '#101010',
            background: '#a1b2c380',
            align: 'right',
        };
        await flush();
        const second = await loadModule(first.storage.getItem(KEY));
        expect(second.mod.subtitleStyle.value).toEqual(first.mod.subtitleStyle.value);
    });

    it('resetSubtitleStyle restores and persists the defaults', async () => {
        const { mod, storage } = await loadModule();
        mod.subtitleStyle.value = { ...DEFAULTS, font: 'mono', align: 'right' };
        await flush();
        mod.resetSubtitleStyle();
        await flush();
        expect(mod.subtitleStyle.value).toEqual(DEFAULTS);
        expect(stored(storage)).toEqual(DEFAULTS);
    });

    it('survives missing storage (private mode)', async () => {
        vi.resetModules();
        vi.stubGlobal('localStorage', undefined);
        const mod = await import('../src/subtitle-style');
        expect(mod.subtitleStyle.value).toEqual(DEFAULTS);
        mod.subtitleStyle.value = { ...DEFAULTS, font: 'mono' };
        await expect(flush()).resolves.toBeUndefined();
        expect(mod.subtitleStyle.value.font).toBe('mono');
    });
});

describe('subtitleOverlayStyle', () => {
    it('maps fonts to family stacks', async () => {
        const { mod } = await loadModule();
        const style = mod.subtitleStyle.value;
        expect(mod.subtitleOverlayStyle({ ...style, font: 'sans' }).fontFamily).toContain(
            'ui-sans-serif',
        );
        expect(mod.subtitleOverlayStyle({ ...style, font: 'serif' }).fontFamily).toContain(
            'Georgia',
        );
        expect(mod.subtitleOverlayStyle({ ...style, font: 'mono' }).fontFamily).toContain(
            'ui-monospace',
        );
    });

    it('scales the font size from sizePercent', async () => {
        const { mod } = await loadModule();
        const style = mod.subtitleStyle.value;
        expect(mod.subtitleOverlayStyle({ ...style, sizePercent: 100 }).fontSize).toBe(
            'calc(1.125rem * 1)',
        );
        expect(mod.subtitleOverlayStyle({ ...style, sizePercent: 150 }).fontSize).toBe(
            'calc(1.125rem * 1.5)',
        );
    });

    it('applies the background hex with the picker alpha', async () => {
        const { mod } = await loadModule();
        const style = mod.subtitleStyle.value;
        expect(mod.subtitleOverlayStyle({ ...style, background: '#112233' }).backgroundColor).toBe(
            'rgba(17, 34, 51, 1)',
        );
        expect(
            mod.subtitleOverlayStyle({ ...style, background: '#11223300' }).backgroundColor,
        ).toBe('rgba(17, 34, 51, 0)');
        expect(
            mod.subtitleOverlayStyle({ ...style, background: '#112233ff' }).backgroundColor,
        ).toBe('rgba(17, 34, 51, 1)');
        expect(mod.subtitleOverlayStyle(style).backgroundColor).toMatch(
            /^rgba\(0, 0, 0, 0\.74\d*\)$/,
        );
    });

    it('maps alignment to text-align and the text colour', async () => {
        const { mod } = await loadModule();
        const style = mod.subtitleStyle.value;
        const left = mod.subtitleOverlayStyle({ ...style, align: 'left' });
        expect(left.textAlign).toBe('left');
        expect(left.color).toBe('#ffffff');
        expect(mod.subtitleOverlayStyle({ ...style }).textAlign).toBe('center');
        expect(mod.subtitleOverlayStyle({ ...style, color: '#ff0000' }).color).toBe('#ff0000');
    });
});

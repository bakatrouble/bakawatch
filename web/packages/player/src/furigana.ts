// Furifont furigana for the non-ASS subtitle overlay. The font draws the readings itself
// (https://furifont.antfu.me/, MIT code, SIL OFL fonts, CC BY-SA 4.0 data); the text stays
// plain. Fonts can't see okurigana (the kana after a kanji run is another script), so the
// reader from @furifont/helper-web finds the runs whose reading the kana decides, and those
// are drawn with `font-feature-settings: "salt" n`. Both the faces and the reading lists are
// fetched from the Furifont site the first time a viewer turns furigana on.
import { loadFurifont, loadOkuriganaReader, type OkuriganaReader } from '@furifont/helper-web';
import { ref } from 'vue';

export type FuriganaMode = 'off' | 'hiragana' | 'romaji';

const SITE = 'https://furifont.antfu.me';
// The release the site serves; its files are immutable per version.
const VERSION = '0.7.0';
// The Sans families' reading lists are byte-identical across the variants.
const READINGS_URL = `${SITE}/fonts/FurifontSansVF.ivs.json?v=${VERSION}`;
const PAIRS_URL = `${SITE}/data/okurigana.json`;

/** The family each furigana mode draws with (Sans only). */
export const FURIFONT_FAMILY: Record<Exclude<FuriganaMode, 'off'>, string> = {
    hiragana: 'Furifont Sans VF',
    romaji: 'Furifont Sans Romaji VF',
};

const FACE_URL: Record<Exclude<FuriganaMode, 'off'>, string> = {
    hiragana: `${SITE}/fonts/FurifontSansVF.woff2?v=${VERSION}`,
    romaji: `${SITE}/fonts/FurifontSansRomajiVF.woff2?v=${VERSION}`,
};

/** The reader once its tables load; undefined until then, or when they fail to load. */
export const okuriganaReader = ref<OkuriganaReader | undefined>(undefined);

const faces = new Map<string, Promise<boolean>>();
let readerLoad: Promise<void> | null = null;

function loadFace(mode: Exclude<FuriganaMode, 'off'>): Promise<boolean> {
    let pending = faces.get(mode);
    if (pending === undefined) {
        pending = loadFurifont({ family: FURIFONT_FAMILY[mode], url: FACE_URL[mode] }).catch(
            (error: unknown) => {
                console.error('furigana.loadFace (promise):', error);
                return false;
            },
        );
        faces.set(mode, pending);
    }
    return pending;
}

function loadReader(): Promise<void> {
    readerLoad ??= loadOkuriganaReader({ pairs: PAIRS_URL, readings: READINGS_URL })
        .then((reader) => {
            okuriganaReader.value = reader;
        })
        .catch((error: unknown) => {
            console.error('furigana.loadReader (promise):', error);
            // Plain text is the fallback; the reader stays unset.
        });
    return readerLoad;
}

/** Loads the face and the reader for a mode; resolves when both are settled. */
export async function ensureFurigana(mode: FuriganaMode): Promise<void> {
    if (mode === 'off') {
        return;
    }
    await Promise.all([loadFace(mode), loadReader()]);
}

/** One piece of a text: plain when `salt` is 0, else drawn with that `salt` value. */
export interface FuriganaPiece {
    text: string;
    salt: number;
}

/** Splits a text at the runs the reader finds. Without a reader the text is one plain piece. */
export function furiganaPieces(text: string, reader: OkuriganaReader | undefined): FuriganaPiece[] {
    if (reader === undefined || text === '') {
        return [{ salt: 0, text }];
    }
    const matches = reader
        .find(text)
        .filter((match) => match.salt > 0)
        .sort((left, right) => left.at - right.at);
    const pieces: FuriganaPiece[] = [];
    let cursor = 0;
    for (const match of matches) {
        if (match.at < cursor) {
            continue;
        }
        if (match.at > cursor) {
            pieces.push({ salt: 0, text: text.slice(cursor, match.at) });
        }
        pieces.push({ salt: match.salt, text: text.slice(match.at, match.at + match.length) });
        cursor = match.at + match.length;
    }
    if (cursor < text.length) {
        pieces.push({ salt: 0, text: text.slice(cursor) });
    }
    return pieces;
}

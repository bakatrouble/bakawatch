// Subtitle overlay style settings: persisted user preferences for
// the Vue-rendered cue overlay (SkinSubtitles.vue). The native <track>
// drawing is hidden globally (see style.css); this module owns the look of
// the replacement box.
import { type CSSProperties, ref, watch } from 'vue';

import { type FuriganaMode, FURIFONT_FAMILY } from './furigana';

export type SubtitleFont = 'sans' | 'serif' | 'mono';
export type SubtitleAlign = 'left' | 'center' | 'right';
/** Where the second track's lines sit against the primary box. */
export type SecondaryPosition = 'top' | 'bottom';

interface SubtitleStyle {
    font: SubtitleFont;
    /** Furigana drawn by Furifont (Sans only); the font choice applies with it off. */
    furigana: FuriganaMode;
    /** Above or below the primary box (WebVTT second track; ASS places itself). */
    secondaryPosition: SecondaryPosition;
    /** 50 to 200 in steps of 10; 100 matches the default cue size. */
    sizePercent: number;
    /** Hex #rrggbb or #rrggbbaa text colour. */
    color: string;
    /** Hex #rrggbb or #rrggbbaa cue-box background; the alpha byte is the box opacity. */
    background: string;
    align: SubtitleAlign;
}

const SUBTITLE_STYLE_KEY = 'bakawatch.subtitleStyle';

const DEFAULT_SUBTITLE_STYLE: SubtitleStyle = {
    align: 'center',
    // 75% opacity (0xbf = 191 of 255).
    background: '#000000bf',
    color: '#ffffff',
    font: 'sans',
    furigana: 'off',
    secondaryPosition: 'top',
    sizePercent: 100,
};

const FONTS = new Set<SubtitleFont>(['sans', 'serif', 'mono']);
const POSITIONS = new Set<SecondaryPosition>(['top', 'bottom']);
const FURIGANA_MODES = new Set<FuriganaMode>(['off', 'hiragana', 'romaji']);
const ALIGNS = new Set<SubtitleAlign>(['left', 'center', 'right']);

function isHexColor(value: unknown): value is string {
    return typeof value === 'string' && /^#[0-9a-fA-F]{6}(?<alpha>[0-9a-fA-F]{2})?$/.test(value);
}

interface ClampIntOptions {
    fallback: number;
    max: number;
    min: number;
    value: unknown;
}

function clampInt(options: ClampIntOptions): number {
    const { fallback, max, min, value } = options;
    if (typeof value !== 'number' || !Number.isFinite(value)) {
        return fallback;
    }
    return Math.min(max, Math.max(min, Math.round(value)));
}

/** Validate unknown JSON, returning defaults for any missing or malformed field. */
function parseSubtitleStyle(raw: unknown): SubtitleStyle {
    if (typeof raw !== 'object' || raw === null) {
        return { ...DEFAULT_SUBTITLE_STYLE };
    }
    const input = raw as Record<string, unknown>;
    const font = FONTS.has(input.font as SubtitleFont)
        ? (input.font as SubtitleFont)
        : DEFAULT_SUBTITLE_STYLE.font;
    let sizePercent = clampInt({
        fallback: DEFAULT_SUBTITLE_STYLE.sizePercent,
        max: 200,
        min: 50,
        value: input.sizePercent,
    });
    // Snap to the 10-step the range input produces.
    sizePercent = Math.min(200, Math.max(50, Math.round(sizePercent / 10) * 10));
    const color = isHexColor(input.color) ? input.color : DEFAULT_SUBTITLE_STYLE.color;
    const background = isHexColor(input.background)
        ? input.background
        : DEFAULT_SUBTITLE_STYLE.background;
    const align = ALIGNS.has(input.align as SubtitleAlign)
        ? (input.align as SubtitleAlign)
        : DEFAULT_SUBTITLE_STYLE.align;
    const furigana = FURIGANA_MODES.has(input.furigana as FuriganaMode)
        ? (input.furigana as FuriganaMode)
        : DEFAULT_SUBTITLE_STYLE.furigana;
    const secondaryPosition = POSITIONS.has(input.secondaryPosition as SecondaryPosition)
        ? (input.secondaryPosition as SecondaryPosition)
        : DEFAULT_SUBTITLE_STYLE.secondaryPosition;
    return {
        align,
        background,
        color,
        font,
        furigana,
        secondaryPosition,
        sizePercent,
    };
}

function serializeSubtitleStyle(style: SubtitleStyle): string {
    return JSON.stringify({
        align: style.align,
        background: style.background,
        color: style.color,
        font: style.font,
        furigana: style.furigana,
        secondaryPosition: style.secondaryPosition,
        sizePercent: style.sizePercent,
    });
}

function storage(): Storage | null {
    try {
        const candidate = globalThis.localStorage;
        if (!candidate || typeof candidate.getItem !== 'function') {
            return null;
        }
        return candidate;
    } catch (error) {
        console.error('subtitle-style.storage:', error);
        // Private mode or no DOM.
        return null;
    }
}

function loadSubtitleStyle(): SubtitleStyle {
    try {
        const raw = storage()?.getItem(SUBTITLE_STYLE_KEY);
        if (!raw) {
            return { ...DEFAULT_SUBTITLE_STYLE };
        }
        return parseSubtitleStyle(JSON.parse(raw) as unknown);
    } catch (error) {
        console.error('subtitle-style.loadSubtitleStyle:', error);
        return { ...DEFAULT_SUBTITLE_STYLE };
    }
}

function saveSubtitleStyle(style: SubtitleStyle): void {
    try {
        storage()?.setItem(SUBTITLE_STYLE_KEY, serializeSubtitleStyle(style));
    } catch (error) {
        console.error('subtitle-style.saveSubtitleStyle:', error);
        // Quota or private mode: the in-memory state still applies.
    }
}

/** Shared reactive state, persisted on every change. */
export const subtitleStyle = ref<SubtitleStyle>(loadSubtitleStyle());

watch(
    subtitleStyle,
    (next) => {
        saveSubtitleStyle(next);
    },
    { deep: true },
);

export function resetSubtitleStyle(): void {
    subtitleStyle.value = { ...DEFAULT_SUBTITLE_STYLE };
}

const FONT_STACKS: Record<SubtitleFont, string> = {
    mono: 'ui-monospace, SFMono-Regular, Menlo, monospace',
    sans: 'Inter_Variable, Inter, ui-sans-serif, system-ui, sans-serif',
    serif: 'Georgia, "Times New Roman", serif',
};

function hexToRgb(hex: string): [number, number, number] {
    const num = Number.parseInt(hex.slice(1, 7), 16);
    if (!Number.isFinite(num)) {
        return [0, 0, 0];
    }
    return [(num >> 16) & 255, (num >> 8) & 255, num & 255];
}

/** Alpha from #rrggbbaa; 1 for #rrggbb. */
function hexToAlpha(hex: string): number {
    if (hex.length !== 9) {
        return 1;
    }
    const alpha = Number.parseInt(hex.slice(7, 9), 16);
    return Number.isFinite(alpha) ? alpha / 255 : 1;
}

/** CSS for the cue overlay box (and the settings preview) from settings. */
export function subtitleOverlayStyle(style: SubtitleStyle): CSSProperties {
    const [red, green, blue] = hexToRgb(style.background);
    const alpha = hexToAlpha(style.background);
    const family =
        style.furigana === 'off'
            ? FONT_STACKS[style.font]
            : `"${FURIFONT_FAMILY[style.furigana]}", ${FONT_STACKS.sans}`;
    return {
        backgroundColor: `rgba(${red}, ${green}, ${blue}, ${alpha})`,
        color: style.color,
        fontFamily: family,
        fontSize: `calc(1.125rem * ${style.sizePercent / 100})`,
        textAlign: style.align,
    };
}

// Subtitle overlay style settings (SYNC-182): persisted user preferences for
// the Vue-rendered cue overlay (SkinSubtitles.vue). The native <track>
// drawing is hidden globally (see style.css); this module owns the look of
// the replacement box.
import { type CSSProperties, ref, watch } from 'vue';

export type SubtitleFont = 'sans' | 'serif' | 'mono';
export type SubtitleAlign = 'left' | 'center' | 'right';

export interface SubtitleStyle {
    font: SubtitleFont;
    /** 50 to 200 in steps of 10; 100 matches the default cue size. */
    sizePercent: number;
    /** Hex #rrggbb text colour. */
    color: string;
    /** Hex #rrggbb cue-box background. */
    background: string;
    /** 0 to 100. */
    backgroundOpacity: number;
    align: SubtitleAlign;
}

export const SUBTITLE_STYLE_KEY = 'bakasync.subtitleStyle';

export const DEFAULT_SUBTITLE_STYLE: SubtitleStyle = {
    font: 'sans',
    sizePercent: 100,
    color: '#ffffff',
    background: '#000000',
    backgroundOpacity: 75,
    align: 'center',
};

const FONTS: readonly SubtitleFont[] = ['sans', 'serif', 'mono'];
const ALIGNS: readonly SubtitleAlign[] = ['left', 'center', 'right'];

function isHexColor(value: unknown): value is string {
    return typeof value === 'string' && /^#[0-9a-fA-F]{6}$/.test(value);
}

function clampInt(value: unknown, min: number, max: number, fallback: number): number {
    if (typeof value !== 'number' || !Number.isFinite(value)) {
        return fallback;
    }
    return Math.min(max, Math.max(min, Math.round(value)));
}

/** Validate unknown JSON, returning defaults for any missing or malformed field. */
export function parseSubtitleStyle(raw: unknown): SubtitleStyle {
    if (typeof raw !== 'object' || raw === null) {
        return { ...DEFAULT_SUBTITLE_STYLE };
    }
    const input = raw as Record<string, unknown>;
    const font = FONTS.includes(input.font as SubtitleFont)
        ? (input.font as SubtitleFont)
        : DEFAULT_SUBTITLE_STYLE.font;
    let sizePercent = clampInt(input.sizePercent, 50, 200, DEFAULT_SUBTITLE_STYLE.sizePercent);
    // Snap to the 10-step the range input produces.
    sizePercent = Math.min(200, Math.max(50, Math.round(sizePercent / 10) * 10));
    const color = isHexColor(input.color) ? input.color : DEFAULT_SUBTITLE_STYLE.color;
    const background = isHexColor(input.background)
        ? input.background
        : DEFAULT_SUBTITLE_STYLE.background;
    const backgroundOpacity = clampInt(
        input.backgroundOpacity,
        0,
        100,
        DEFAULT_SUBTITLE_STYLE.backgroundOpacity,
    );
    const align = ALIGNS.includes(input.align as SubtitleAlign)
        ? (input.align as SubtitleAlign)
        : DEFAULT_SUBTITLE_STYLE.align;
    return { font, sizePercent, color, background, backgroundOpacity, align };
}

export function serializeSubtitleStyle(style: SubtitleStyle): string {
    return JSON.stringify({
        font: style.font,
        sizePercent: style.sizePercent,
        color: style.color,
        background: style.background,
        backgroundOpacity: style.backgroundOpacity,
        align: style.align,
    });
}

function storage(): Storage | null {
    try {
        const candidate = globalThis.localStorage;
        if (!candidate || typeof candidate.getItem !== 'function') {
            return null;
        }
        return candidate;
    } catch {
        // Private mode or no DOM.
        return null;
    }
}

export function loadSubtitleStyle(): SubtitleStyle {
    try {
        const raw = storage()?.getItem(SUBTITLE_STYLE_KEY);
        if (!raw) {
            return { ...DEFAULT_SUBTITLE_STYLE };
        }
        return parseSubtitleStyle(JSON.parse(raw) as unknown);
    } catch {
        return { ...DEFAULT_SUBTITLE_STYLE };
    }
}

export function saveSubtitleStyle(style: SubtitleStyle): void {
    try {
        storage()?.setItem(SUBTITLE_STYLE_KEY, serializeSubtitleStyle(style));
    } catch {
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
    sans: 'Inter_Variable, Inter, ui-sans-serif, system-ui, sans-serif',
    serif: 'Georgia, "Times New Roman", serif',
    mono: 'ui-monospace, SFMono-Regular, Menlo, monospace',
};

function hexToRgb(hex: string): [number, number, number] {
    const clean = hex.slice(1);
    const num = Number.parseInt(clean, 16);
    if (!Number.isFinite(num)) {
        return [0, 0, 0];
    }
    return [(num >> 16) & 255, (num >> 8) & 255, num & 255];
}

/** CSS for the cue overlay box (and the settings preview) from settings. */
export function subtitleOverlayStyle(style: SubtitleStyle): CSSProperties {
    const [r, g, b] = hexToRgb(style.background);
    const alpha = Math.min(1, Math.max(0, style.backgroundOpacity / 100));
    return {
        fontFamily: FONT_STACKS[style.font],
        fontSize: `calc(1.125rem * ${style.sizePercent / 100})`,
        backgroundColor: `rgba(${r}, ${g}, ${b}, ${alpha})`,
        color: style.color,
        textAlign: style.align,
    };
}

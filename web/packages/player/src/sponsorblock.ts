// SponsorBlock on the room: parsing of the wire segments, room
// settings and skip state, plus the seekbar overlay and label helpers. Pure;
// the skin components draw the result and the server does the skipping.

// Per-category choice of the room. `skip` seeks past the segment on the
// server, `show` only draws it, `off` neither draws nor skips.
export type SponsorMode = 'skip' | 'show' | 'off';

// One segment on the item timeline, in seconds, with the room's mode for its
// category. Only segments the room does not turn off reach the seekbar.
export interface SponsorMark {
    startSec: number;
    endSec: number;
    category: string;
    mode: SponsorMode;
}

// The room's SponsorBlock settings as the snapshot carries them.
export interface SponsorBlockSettings {
    enabled: boolean;
    categories: Record<string, SponsorMode>;
}

// A segment the server is about to skip, or one it skipped (undo target).
interface SponsorSkipView {
    startSec: number;
    endSec: number;
    category: string;
    atMs: number | null;
}

// `playback.sponsor` of the room clock: the pending skip and the last skip.
export interface SponsorPlaybackView {
    itemId: string;
    pending: SponsorSkipView | null;
    lastSkip: SponsorSkipView | null;
}

// Category ids the room knows, in the order the settings list shows them.
export const SPONSOR_CATEGORIES: readonly string[] = [
    'sponsor',
    'selfpromo',
    'interaction',
    'intro',
    'outro',
    'preview',
    'filler',
    'music_offtopic',
];

export const SPONSOR_CATEGORY_LABELS: Readonly<Record<string, string>> = {
    filler: 'Filler',
    interaction: 'Interaction reminder',
    intro: 'Intro',
    music_offtopic: 'Off-topic music',
    outro: 'Outro',
    preview: 'Preview',
    selfpromo: 'Self-promo',
    sponsor: 'Sponsor',
};

// Bar colors per category, as the SponsorBlock community draws them.
const SPONSOR_CATEGORY_COLORS: Readonly<Record<string, string>> = {
    filler: '#7300ff',
    interaction: '#cc00ff',
    intro: '#00ffff',
    music_offtopic: '#ff9900',
    outro: '#0202ed',
    preview: '#008fd6',
    selfpromo: '#ffff00',
    sponsor: '#00d400',
};

// The server's defaults: sponsor, self-promo and interaction reminders are
// skipped; the rest is only shown. Used when a snapshot has no settings.
export const DEFAULT_SPONSOR_SETTINGS: SponsorBlockSettings = {
    categories: Object.fromEntries(
        SPONSOR_CATEGORIES.map((category) => [
            category,
            ['sponsor', 'selfpromo', 'interaction'].includes(category) ? 'skip' : 'show',
        ]),
    ) as Record<string, SponsorMode>,
    enabled: true,
};

function asRecord(value: unknown): Record<string, unknown> | null {
    return typeof value === 'object' && value !== null && !Array.isArray(value)
        ? (value as Record<string, unknown>)
        : null;
}

function isMode(value: unknown): value is SponsorMode {
    return value === 'skip' || value === 'show' || value === 'off';
}

// Mode of one category: the room's explicit choice, else the default.
export function sponsorModeOf(settings: SponsorBlockSettings, category: string): SponsorMode {
    return settings.categories[category] ?? DEFAULT_SPONSOR_SETTINGS.categories[category] ?? 'show';
}

// Wire `sponsorBlock` settings. Null when the frame carries none.
export function parseSponsorSettings(raw: unknown): SponsorBlockSettings | null {
    const record = asRecord(raw);
    if (!record || typeof record.enabled !== 'boolean') {
        return null;
    }
    const categories: Record<string, SponsorMode> = {};
    const rawCategories = asRecord(record.categories) ?? {};
    for (const category of SPONSOR_CATEGORIES) {
        const mode = rawCategories[category];
        if (isMode(mode)) {
            categories[category] = mode;
        }
    }
    return { categories, enabled: record.enabled };
}

// Wire `sponsorSegments` (`{startMs, endMs, category, actionType}`) as seconds,
// sorted by start. Malformed entries and unknown categories are dropped. The
// result has no mode yet; `visibleSponsorMarks` adds it.
export function parseSponsorSegments(raw: unknown): Omit<SponsorMark, 'mode'>[] {
    if (!Array.isArray(raw)) {
        return [];
    }
    const marks: Omit<SponsorMark, 'mode'>[] = [];
    for (const entry of raw) {
        const record = asRecord(entry);
        if (record) {
            const segment = sponsorSegmentOf(record);
            if (segment) {
                marks.push(segment);
            }
        }
    }
    return marks.toSorted((a, b) => a.startSec - b.startSec);
}

function sponsorSegmentOf(record: Record<string, unknown>): Omit<SponsorMark, 'mode'> | null {
    const { startMs, endMs, category } = record;
    if (
        typeof startMs !== 'number' ||
        typeof endMs !== 'number' ||
        !Number.isFinite(startMs) ||
        !Number.isFinite(endMs) ||
        startMs < 0 ||
        endMs <= startMs ||
        typeof category !== 'string' ||
        !SPONSOR_CATEGORIES.includes(category)
    ) {
        return null;
    }
    return { category, endSec: endMs / 1000, startSec: startMs / 1000 };
}

// The segments the room shows: none when SponsorBlock is off for the room,
// and none in a category the room set to `off`.
export function visibleSponsorMarks(
    segments: Omit<SponsorMark, 'mode'>[],
    settings: SponsorBlockSettings,
): SponsorMark[] {
    if (!settings.enabled) {
        return [];
    }
    return segments
        .map((segment) => ({ ...segment, mode: sponsorModeOf(settings, segment.category) }))
        .filter((segment) => segment.mode !== 'off');
}

function parseSkip(raw: unknown): SponsorSkipView | null {
    const record = asRecord(raw);
    if (!record) {
        return null;
    }
    const { startMs, endMs, category } = record;
    const atMs = typeof record.atMs === 'number' ? record.atMs : null;
    if (
        typeof startMs !== 'number' ||
        typeof endMs !== 'number' ||
        typeof category !== 'string' ||
        !Number.isFinite(startMs) ||
        !Number.isFinite(endMs)
    ) {
        return null;
    }
    return { atMs, category, endSec: endMs / 1000, startSec: startMs / 1000 };
}

// The wire `sponsor` block of the room clock. Null when the room has no
// SponsorBlock activity (the server then omits the block).
export function parseSponsorPlayback(raw: unknown): SponsorPlaybackView | null {
    const record = asRecord(raw);
    if (!record) {
        return null;
    }
    return {
        itemId: typeof record.itemId === 'string' ? record.itemId : '',
        lastSkip: parseSkip(record.lastSkip),
        pending: parseSkip(record.pending),
    };
}

// `m:ss`, or `h:mm:ss` from an hour on.
function formatClock(seconds: number): string {
    const total = Math.max(0, Math.floor(Number.isFinite(seconds) ? seconds : 0));
    const hours = Math.floor(total / 3600);
    const minutes = Math.floor((total % 3600) / 60);
    const secs = String(total % 60).padStart(2, '0');
    if (hours > 0) {
        return `${hours}:${String(minutes).padStart(2, '0')}:${secs}`;
    }
    return `${minutes}:${secs}`;
}

// Category name for a segment, falling back to the raw id.
export function sponsorCategoryLabel(category: string): string {
    return SPONSOR_CATEGORY_LABELS[category] ?? category;
}

// Hover legend and toast text: "Sponsor · 1:02–1:45".
export function sponsorMarkLabel(
    mark: Pick<SponsorMark, 'category' | 'startSec' | 'endSec'>,
): string {
    return `${sponsorCategoryLabel(mark.category)} · ${formatClock(mark.startSec)}–${formatClock(mark.endSec)}`;
}

// The segment that holds `seconds`, if any. The first one wins when segments overlap.
export function sponsorMarkAt(marks: readonly SponsorMark[], seconds: number): SponsorMark | null {
    return marks.find((mark) => seconds >= mark.startSec && seconds < mark.endSec) ?? null;
}

// Overlay box of a segment on the rail, in percent of the duration. Null when
// the duration is unknown.
export function sponsorMarkStyle(
    mark: Pick<SponsorMark, 'startSec' | 'endSec' | 'category'>,
    duration: number,
): { left: string; width: string; background: string } | null {
    if (!Number.isFinite(duration) || duration <= 0) {
        return null;
    }
    const start = Math.min(duration, Math.max(0, mark.startSec));
    const end = Math.min(duration, Math.max(start, mark.endSec));
    const color = SPONSOR_CATEGORY_COLORS[mark.category] ?? '#ffffff';
    return {
        background: color,
        left: `${(start / duration) * 100}%`,
        width: `${((end - start) / duration) * 100}%`,
    };
}

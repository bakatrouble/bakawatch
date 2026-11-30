// Chapters of the current playlist item: parsing of the item's
// `chapters` wire entries and the seekbar layout built from them. Pure helpers;
// the skin components draw the result.

// One chapter on the item timeline, in seconds (the player's unit).
export interface ChapterMark {
    startSec: number;
    endSec: number;
    // Extractor title; empty when the extractor gave none.
    title: string;
}

// One seekbar segment: a chapter (or the whole timeline when there are none)
// as a share of the duration. Gaps are the pixels kept clear at each side that
// touches a neighbour, so boundaries read as separate segments.
interface SeekSegment {
    index: number;
    startSec: number;
    endSec: number;
    startPct: number;
    widthPct: number;
    gapStartPx: number;
    gapEndPx: number;
}

// Width of the clear gap at each chapter boundary, in CSS pixels (half per side).
const CHAPTER_GAP_PX = 1;

function asRecord(value: unknown): Record<string, unknown> | null {
    return typeof value === 'object' && value !== null && !Array.isArray(value)
        ? (value as Record<string, unknown>)
        : null;
}

// One wire chapter entry as a mark, or null when the entry is malformed.
function chapterFromEntry(entry: unknown): ChapterMark | null {
    const record = asRecord(entry);
    if (!record) {
        return null;
    }
    const { startMs } = record;
    const { endMs } = record;
    if (
        typeof startMs !== 'number' ||
        typeof endMs !== 'number' ||
        !Number.isFinite(startMs) ||
        !Number.isFinite(endMs) ||
        startMs < 0 ||
        endMs <= startMs
    ) {
        return null;
    }
    return {
        endSec: endMs / 1000,
        startSec: startMs / 1000,
        title: typeof record.title === 'string' ? record.title.trim() : '',
    };
}

// Wire chapters (`{startMs, endMs, title}`) as seconds. Malformed entries are
// dropped, the rest sorted by start. Fewer than two chapters is no chapter list.
export function parseChapters(raw: unknown): ChapterMark[] {
    if (!Array.isArray(raw)) {
        return [];
    }
    const marks = raw
        .map((entry) => chapterFromEntry(entry))
        .filter((mark): mark is ChapterMark => mark !== null);
    marks.sort((a, b) => a.startSec - b.startSec);
    return marks.length >= 2 ? marks : [];
}

// Index of the chapter playing at `seconds`, or -1 when none (or no chapters).
export function chapterIndexAt(chapters: readonly ChapterMark[], seconds: number): number {
    if (!Number.isFinite(seconds)) {
        return -1;
    }
    for (let index = 0; index < chapters.length; index += 1) {
        const chapter = chapters[index];
        if (chapter && seconds >= chapter.startSec && seconds < chapter.endSec) {
            return index;
        }
    }
    const last = chapters.length - 1;
    const tail = chapters[last];
    return tail !== undefined && seconds >= tail.startSec && seconds <= tail.endSec ? last : -1;
}

// The label shown for a chapter: its title, or `Chapter n` when untitled.
export function chapterLabel(chapter: ChapterMark, index: number): string {
    return chapter.title !== '' ? chapter.title : `Chapter ${index + 1}`;
}

// Seekbar segments for `duration` seconds. Without chapters (or without a known
// duration) the rail is one whole-width segment, which draws exactly as the
// plain seekbar. Chapters are clamped to the duration.
export function seekSegments(chapters: readonly ChapterMark[], duration: number): SeekSegment[] {
    const spans =
        duration > 0 && chapters.length >= 2
            ? chapters
                  .map((chapter) => ({
                      endSec: Math.min(Math.max(chapter.endSec, 0), duration),
                      startSec: Math.min(Math.max(chapter.startSec, 0), duration),
                  }))
                  .filter((span) => span.endSec > span.startSec)
            : [];
    if (spans.length === 0) {
        return [
            {
                endSec: Math.max(duration, 0),
                gapEndPx: 0,
                gapStartPx: 0,
                index: 0,
                startPct: 0,
                startSec: 0,
                widthPct: 100,
            },
        ];
    }
    return spans.map((span, index) => ({
        endSec: span.endSec,
        gapEndPx: index < spans.length - 1 ? CHAPTER_GAP_PX : 0,
        gapStartPx: index > 0 ? CHAPTER_GAP_PX : 0,
        index,
        startPct: (span.startSec / duration) * 100,
        startSec: span.startSec,
        widthPct: ((span.endSec - span.startSec) / duration) * 100,
    }));
}

// CSS placement of one segment inside the track: the gaps are carved out of
// both neighbouring edges.
export function segmentStyle(segment: SeekSegment): { left: string; width: string } {
    const left =
        segment.gapStartPx > 0
            ? `calc(${segment.startPct}% + ${segment.gapStartPx}px)`
            : `${segment.startPct}%`;
    const gap = segment.gapStartPx + segment.gapEndPx;
    const width = gap > 0 ? `calc(${segment.widthPct}% - ${gap}px)` : `${segment.widthPct}%`;
    return { left, width };
}

// Share (0..100) of a segment covered up to `seconds`: the fill and the buffered
// range are both measured per segment.
export function coveredWithin(segment: SeekSegment, seconds: number): number {
    if (!Number.isFinite(seconds)) {
        return 0;
    }
    const length = segment.endSec - segment.startSec;
    if (!(length > 0)) {
        return 0;
    }
    const share = (seconds - segment.startSec) / length;
    return Math.min(100, Math.max(0, share * 100));
}

// Seekbar preview bubble text: `Chapter title · 12:34` under a chapter, the
// time alone outside any chapter.
export function previewLabel(
    chapters: readonly ChapterMark[],
    seconds: number,
    timeText: string,
): string {
    const index = chapterIndexAt(chapters, seconds);
    const chapter = chapters[index];
    return chapter === undefined ? timeText : `${chapterLabel(chapter, index)} · ${timeText}`;
}

// Segment under a point at `percent` (0..100) of the whole track, or -1.
export function segmentIndexAt(segments: readonly SeekSegment[], percent: number): number {
    for (const segment of segments) {
        if (percent >= segment.startPct && percent < segment.startPct + segment.widthPct) {
            return segment.index;
        }
    }
    return -1;
}

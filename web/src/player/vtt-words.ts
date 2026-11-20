// WebVTT cue payloads as karaoke words (SYNC-181 follow-up). A payload is split at its timing tags
// (<hh:mm:ss.mmm> or <mm:ss.mmm>); every other tag (<c.class>, </c>, <v>, <i>) is dropped. Each
// piece of text carries the time it starts at, and a word is "future" while that time is ahead of
// the playhead. Pure: no DOM, so it runs under the node test environment.

export interface TimedPiece {
    text: string;
    start: number;
}

export interface KaraokeWord {
    text: string;
    future: boolean;
}

// Group 1 is the timing tag's time; any other <...> is a tag to drop.
const TAG = /<((?:\d{2}:)?\d{2}:\d{2}\.\d{3})>|<[^>]*>/g;

const NAMED_ENTITIES: Record<string, string> = {
    amp: '&',
    lt: '<',
    gt: '>',
    quot: '"',
    apos: "'",
    nbsp: ' ',
    lrm: '‎',
    rlm: '‏',
};

export function parseTime(stamp: string): number {
    const parts = stamp.split(':');
    const seconds = Number.parseFloat(parts.pop() ?? '0');
    const minutes = Number.parseInt(parts.pop() ?? '0', 10);
    const hours = Number.parseInt(parts.pop() ?? '0', 10);
    return hours * 3600 + minutes * 60 + seconds;
}

// Decodes character references. Unknown names are left as written.
export function decodeEntities(text: string): string {
    return text.replace(/&(#x[0-9a-fA-F]+|#\d+|[a-zA-Z]+);/g, (whole, name: string) => {
        if (name.startsWith('#x') || name.startsWith('#X')) {
            return String.fromCodePoint(Number.parseInt(name.slice(2), 16));
        }
        if (name.startsWith('#')) {
            return String.fromCodePoint(Number.parseInt(name.slice(1), 10));
        }
        return NAMED_ENTITIES[name] ?? whole;
    });
}

// Splits a payload into timed pieces. Text before the first timing tag starts at cueStart.
// Leading and trailing spaces are kept: they separate the words.
export function timedPieces(payload: string, cueStart: number): TimedPiece[] {
    const out: TimedPiece[] = [];
    let start = cueStart;
    let last = 0;
    const push = (raw: string): void => {
        if (raw !== '') {
            out.push({ text: decodeEntities(raw), start });
        }
    };
    for (const match of payload.matchAll(TAG)) {
        const at = match.index ?? 0;
        push(payload.slice(last, at));
        if (match[1] !== undefined) {
            start = parseTime(match[1]);
        }
        last = at + match[0].length;
    }
    push(payload.slice(last));
    return out;
}

// Pieces as lines of words: a newline in a piece starts a new line. Lines with no visible text
// are dropped (rolling captions repeat a blank line).
export function karaokeLines(pieces: TimedPiece[], now: number): KaraokeWord[][] {
    const lines: KaraokeWord[][] = [[]];
    for (const piece of pieces) {
        piece.text.split('\n').forEach((part, index) => {
            if (index > 0) {
                lines.push([]);
            }
            if (part !== '') {
                lines[lines.length - 1]?.push({ text: part, future: piece.start > now });
            }
        });
    }
    return lines.filter((words) => words.some((word) => word.text.trim() !== ''));
}

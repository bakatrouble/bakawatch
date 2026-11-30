// WebVTT cue payloads as karaoke words. A payload is split at its timing tags
// (<hh:mm:ss.mmm> or <mm:ss.mmm>); every other tag (<c.class>, </c>, <v>, <i>) is dropped. Each
// piece of text carries the time it starts at, and a word is "future" while that time is ahead of
// the playhead. Pure: no DOM, so it runs under the node test environment.

interface TimedPiece {
    text: string;
    start: number;
}

export interface KaraokeWord {
    text: string;
    future: boolean;
}

// Group `time` is the timing tag's time; any other <...> is a tag to drop.
const TAG = /<(?<time>(?:\d{2}:)?\d{2}:\d{2}\.\d{3})>|<[^>]*>/g;

const NAMED_ENTITIES: Record<string, string> = {
    amp: '&',
    apos: "'",
    gt: '>',
    lrm: '‎',
    lt: '<',
    nbsp: ' ',
    quot: '"',
    rlm: '‏',
};

function parseTime(stamp: string): number {
    const parts = stamp.split(':');
    const seconds = Number.parseFloat(parts.pop() ?? '0');
    const minutes = Number.parseInt(parts.pop() ?? '0', 10);
    const hours = Number.parseInt(parts.pop() ?? '0', 10);
    return hours * 3600 + minutes * 60 + seconds;
}

function pushPiece(out: TimedPiece[], raw: string, start: number): void {
    if (raw !== '') {
        out.push({ start, text: decodeEntities(raw) });
    }
}

interface PieceCursor {
    last: number;
    start: number;
}

interface PieceSink {
    out: TimedPiece[];
    payload: string;
}

function consumeTag(cursor: PieceCursor, sink: PieceSink, match: RegExpMatchArray): void {
    const at = match.index ?? 0;
    pushPiece(sink.out, sink.payload.slice(cursor.last, at), cursor.start);
    const tagTime = match.groups?.time;
    if (tagTime !== undefined) {
        cursor.start = parseTime(tagTime);
    }
    cursor.last = at + match[0].length;
}

// Decodes character references. Unknown names are left as written.
function decodeEntities(text: string): string {
    return text.replace(/&(?<entity>#x[0-9a-fA-F]+|#\d+|[a-zA-Z]+);/g, (whole, name: string) => {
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
    const cursor: PieceCursor = { last: 0, start: cueStart };
    const sink: PieceSink = { out, payload };
    for (const match of payload.matchAll(TAG)) {
        consumeTag(cursor, sink, match);
    }
    pushPiece(out, payload.slice(cursor.last), cursor.start);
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
                lines[lines.length - 1]?.push({ future: piece.start > now, text: part });
            }
        });
    }
    return lines.filter((words) => words.some((word) => word.text.trim() !== ''));
}

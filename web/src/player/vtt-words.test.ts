import { describe, expect, it } from 'vitest';
import { decodeEntities, karaokeLines, parseTime, timedPieces } from './vtt-words';

// Lines from a YouTube-style rolling caption (word timing on every word).
const ROLLING =
    "this<00:00:04.560><c> journey,</c><00:00:04.960><c> we'll</c><00:00:05.200><c> have</c>";

describe('parseTime', () => {
    it('reads mm:ss.mmm and hh:mm:ss.mmm', () => {
        expect(parseTime('00:04.560')).toBeCloseTo(4.56);
        expect(parseTime('01:07:15.119')).toBeCloseTo(4035.119);
    });
});

describe('decodeEntities', () => {
    it('decodes named and numeric references, keeps unknown names', () => {
        expect(decodeEntities('a &amp; b &lt;c&gt; &#39;d&#39; &#x41; &foo;')).toBe(
            "a & b <c> 'd' A &foo;",
        );
    });
});

describe('timedPieces', () => {
    it('drops every tag but keeps the leading space of each word', () => {
        const pieces = timedPieces(ROLLING, 4.4);
        expect(pieces.map((p) => p.text)).toEqual(['this', ' journey,', " we'll", ' have']);
    });

    it('starts text before the first timing tag at the cue start', () => {
        const pieces = timedPieces(ROLLING, 4.4);
        expect(pieces[0]?.start).toBe(4.4);
        expect(pieces[1]?.start).toBeCloseTo(4.56);
        expect(pieces[3]?.start).toBeCloseTo(5.2);
    });

    it('counts timing tags separately from <c> tags', () => {
        const timing = ROLLING.match(/<\d{2}:\d{2}:\d{2}\.\d{3}>/g) ?? [];
        const other = ROLLING.match(/<\/?c>/g) ?? [];
        expect(timing).toHaveLength(3);
        expect(other).toHaveLength(6);
    });
});

describe('karaokeLines', () => {
    it('greys words whose time is still ahead', () => {
        const lines = karaokeLines(timedPieces(ROLLING, 4.4), 4.7);
        const words = lines[0] ?? [];
        expect(words.map((w) => w.future)).toEqual([false, false, true, true]);
    });

    it('splits on newlines and drops lines with no visible text', () => {
        const lines = karaokeLines(timedPieces(' \nI<00:00:00.240><c> am</c>\n ', 0), 1);
        expect(lines.map((line) => line.map((w) => w.text).join(''))).toEqual(['I am']);
    });

    it('keeps a plain cue as one line with no greyed words', () => {
        const lines = karaokeLines(timedPieces('I am going for 100% Steam', 2), 3);
        expect(lines).toEqual([[{ text: 'I am going for 100% Steam', future: false }]]);
    });
});

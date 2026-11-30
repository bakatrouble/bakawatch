import { describe, expect, it } from 'vitest';

import {
    YOUTUBE_PLAYER_STATE,
    extractYouTubeVideoId,
    youtubeStateToSyncEvent,
} from '../src/youtube';

describe('extractYouTubeVideoId', () => {
    it('recognises the three YouTube hosts and their subdomains', () => {
        expect(extractYouTubeVideoId('https://www.youtube.com/watch?v=dQw4w9WgXcQ')).toBe(
            'dQw4w9WgXcQ',
        );
        expect(extractYouTubeVideoId('https://m.youtube.com/watch?v=dQw4w9WgXcQ')).toBe(
            'dQw4w9WgXcQ',
        );
        expect(extractYouTubeVideoId('https://music.youtube.com/watch?v=dQw4w9WgXcQ')).toBe(
            'dQw4w9WgXcQ',
        );
        expect(extractYouTubeVideoId('https://youtu.be/dQw4w9WgXcQ')).toBe('dQw4w9WgXcQ');
        expect(extractYouTubeVideoId('https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ')).toBe(
            'dQw4w9WgXcQ',
        );
    });

    it('rejects other providers, direct files, lookalike hosts and garbage', () => {
        expect(extractYouTubeVideoId('https://vimeo.com/12345')).toBeNull();
        expect(extractYouTubeVideoId('https://example.com/video.mp4')).toBeNull();
        expect(extractYouTubeVideoId('https://example.com/watch?v=dQw4w9WgXcQ')).toBeNull();
        expect(extractYouTubeVideoId('https://fakeyoutube.com/watch?v=dQw4w9WgXcQ')).toBeNull();
        expect(extractYouTubeVideoId('not a url')).toBeNull();
        expect(extractYouTubeVideoId('')).toBeNull();
    });

    it('parses watch, short, embed, shorts and live URLs', () => {
        expect(extractYouTubeVideoId('https://www.youtube.com/watch?v=dQw4w9WgXcQ')).toBe(
            'dQw4w9WgXcQ',
        );
        expect(extractYouTubeVideoId('https://youtu.be/dQw4w9WgXcQ')).toBe('dQw4w9WgXcQ');
        expect(extractYouTubeVideoId('https://www.youtube.com/embed/dQw4w9WgXcQ')).toBe(
            'dQw4w9WgXcQ',
        );
        expect(extractYouTubeVideoId('https://www.youtube.com/shorts/dQw4w9WgXcQ')).toBe(
            'dQw4w9WgXcQ',
        );
        expect(extractYouTubeVideoId('https://www.youtube.com/live/dQw4w9WgXcQ')).toBe(
            'dQw4w9WgXcQ',
        );
        expect(
            extractYouTubeVideoId('https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?rel=0'),
        ).toBe('dQw4w9WgXcQ');
    });

    it('tolerates extra query params and surrounding whitespace', () => {
        expect(extractYouTubeVideoId('  https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s  ')).toBe(
            'dQw4w9WgXcQ',
        );
        expect(extractYouTubeVideoId('https://youtu.be/dQw4w9WgXcQ?t=42')).toBe('dQw4w9WgXcQ');
    });

    it('returns null without a usable id or off YouTube', () => {
        expect(extractYouTubeVideoId('https://www.youtube.com/watch')).toBeNull();
        expect(extractYouTubeVideoId('https://www.youtube.com/watch?v=!!')).toBeNull();
        expect(extractYouTubeVideoId('https://vimeo.com/12345')).toBeNull();
        expect(extractYouTubeVideoId('not a url')).toBeNull();
    });
});

describe('youtubeStateToSyncEvent', () => {
    it('maps playing to local-play and paused/ended to local-pause', () => {
        expect(youtubeStateToSyncEvent(YOUTUBE_PLAYER_STATE.playing)).toBe('local-play');
        expect(youtubeStateToSyncEvent(YOUTUBE_PLAYER_STATE.paused)).toBe('local-pause');
        expect(youtubeStateToSyncEvent(YOUTUBE_PLAYER_STATE.ended)).toBe('local-pause');
    });

    it('maps buffering, cueing and unstarted to no sync event', () => {
        expect(youtubeStateToSyncEvent(YOUTUBE_PLAYER_STATE.buffering)).toBeNull();
        expect(youtubeStateToSyncEvent(YOUTUBE_PLAYER_STATE.cued)).toBeNull();
        expect(youtubeStateToSyncEvent(YOUTUBE_PLAYER_STATE.unstarted)).toBeNull();
    });

    it('reads the IFrame API numeric states as documented', () => {
        expect(youtubeStateToSyncEvent(1)).toBe('local-play');
        expect(youtubeStateToSyncEvent(2)).toBe('local-pause');
        expect(youtubeStateToSyncEvent(0)).toBe('local-pause');
        expect(youtubeStateToSyncEvent(3)).toBeNull();
        expect(youtubeStateToSyncEvent(5)).toBeNull();
        expect(youtubeStateToSyncEvent(-1)).toBeNull();
    });
});

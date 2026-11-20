import { describe, expect, it } from 'vitest';
import {
    extractYouTubeVideoId,
    isYouTubeBuffering,
    isYouTubeUrl,
    YOUTUBE_PLAYER_STATE,
    youtubeStateToSyncEvent,
} from './youtube';

describe('isYouTubeUrl', () => {
    it('matches the three YouTube hosts and their subdomains', () => {
        expect(isYouTubeUrl('https://www.youtube.com/watch?v=dQw4w9WgXcQ')).toBe(true);
        expect(isYouTubeUrl('https://m.youtube.com/watch?v=dQw4w9WgXcQ')).toBe(true);
        expect(isYouTubeUrl('https://music.youtube.com/watch?v=dQw4w9WgXcQ')).toBe(true);
        expect(isYouTubeUrl('https://youtu.be/dQw4w9WgXcQ')).toBe(true);
        expect(isYouTubeUrl('https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ')).toBe(true);
    });

    it('rejects other providers, direct files and garbage', () => {
        expect(isYouTubeUrl('https://vimeo.com/12345')).toBe(false);
        expect(isYouTubeUrl('https://example.com/video.mp4')).toBe(false);
        expect(isYouTubeUrl('https://example.com/watch?v=dQw4w9WgXcQ')).toBe(false);
        expect(isYouTubeUrl('https://fakeyoutube.com/watch?v=dQw4w9WgXcQ')).toBe(false);
        expect(isYouTubeUrl('not a url')).toBe(false);
        expect(isYouTubeUrl('')).toBe(false);
    });
});

describe('extractYouTubeVideoId', () => {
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

    it('detects buffering only for the buffering state', () => {
        expect(isYouTubeBuffering(YOUTUBE_PLAYER_STATE.buffering)).toBe(true);
        expect(isYouTubeBuffering(YOUTUBE_PLAYER_STATE.playing)).toBe(false);
        expect(isYouTubeBuffering(YOUTUBE_PLAYER_STATE.paused)).toBe(false);
    });
});

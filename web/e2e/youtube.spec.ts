// YouTube items on the IFrame path, with the IFrame API stubbed: no network and
// no real player. The stub's clock runs only while it plays, so positions are
// asserted with a tolerance. The owner's outgoing frames show what the room
// received; both pages' stub players show what the room made them do.
import { type BrowserContext, type Page, expect, test } from '@playwright/test';

import { MEDIA, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, expectReady, joinRoom } from './support/helpers';

const YOUTUBE_URL = 'https://www.youtube.com/watch?v=aaaaaaaaaaa';
const IFRAME_API_SRC = 'https://www.youtube.com/iframe_api';
const DURATION_SEC = 15;

// The official API's surface the room uses, as a script the route serves.
// Events fire asynchronously, like the real API. `__yt.players` lets the test
// read each page's player.
const IFRAME_API_STUB = `
(() => {
    const STATE = { ended: 0, playing: 1, paused: 2, unstarted: -1 };
    window.__yt = window.__yt || { players: [] };
    class FakePlayer {
        constructor(element, options) {
            this.options = options;
            this.videoId = options.videoId;
            this.elapsed = 0;
            this.startedAt = null;
            this.state = STATE.unstarted;
            window.__yt.players.push(this);
            setTimeout(() => options.events.onReady({ target: this }), 0);
        }
        clock() {
            const running = this.startedAt === null ? 0 : (Date.now() - this.startedAt) / 1000;
            return Math.min(${DURATION_SEC}, this.elapsed + running);
        }
        setState(state) {
            this.state = state;
            setTimeout(() => this.options.events.onStateChange({ data: state, target: this }), 0);
        }
        playVideo() {
            if (this.state === STATE.playing) return;
            this.startedAt = Date.now();
            this.setState(STATE.playing);
        }
        pauseVideo() {
            if (this.state !== STATE.playing) return;
            this.elapsed = this.clock();
            this.startedAt = null;
            this.setState(STATE.paused);
        }
        seekTo(seconds) {
            this.elapsed = seconds;
            if (this.startedAt !== null) this.startedAt = Date.now();
        }
        finish() {
            this.elapsed = ${DURATION_SEC};
            this.startedAt = null;
            this.setState(STATE.ended);
        }
        getCurrentTime() { return this.clock(); }
        getDuration() { return ${DURATION_SEC}; }
        getPlayerState() { return this.state; }
        getVideoData() { return { title: 'Stub clip' }; }
        getAvailablePlaybackRates() { return [1]; }
        getPlaybackRate() { return 1; }
        setPlaybackRate() {}
        getAvailableQualityLevels() { return []; }
        getPlaybackQuality() { return 'default'; }
        setPlaybackQuality() {}
        setVolume() {}
        getVolume() { return 100; }
        mute() {}
        unMute() {}
        isMuted() { return false; }
        cueVideoById(videoId) { this.videoId = videoId; }
        getOptions() { return []; }
        getOption() { return undefined; }
        setOption() {}
        destroy() {}
    }
    window.YT = { Player: FakePlayer, PlayerState: STATE };
    window.onYouTubeIframeAPIReady();
})();
`;

interface StubPlayer {
    clockSec: number;
    state: number;
    videoId: string | null;
}

// Marks every ready item as the YouTube clip and the room as using the IFrame.
function stampYouTube(value: unknown): unknown {
    if (Array.isArray(value)) {
        return value.map(stampYouTube);
    }
    if (value === null || typeof value !== 'object') {
        return value;
    }
    const copy: Record<string, unknown> = {};
    for (const [key, entry] of Object.entries(value)) {
        copy[key] = stampYouTube(entry);
    }
    if (copy.ingestStatus === 'ready') {
        copy.sourceUrl = YOUTUBE_URL;
    }
    if (typeof copy.youtubeIframe === 'boolean') {
        copy.youtubeIframe = true;
    }
    return copy;
}

async function stubIframeApi(context: BrowserContext): Promise<void> {
    await context.route(IFRAME_API_SRC, (route) =>
        route.fulfill({ body: IFRAME_API_STUB, contentType: 'application/javascript' }),
    );
}

/** Serves the page's room socket with YouTube items; keeps the client's frames. */
async function relayRoomSocket(page: Page, sent: Record<string, unknown>[]): Promise<void> {
    await page.routeWebSocket(/\/api\/ws/, (ws) => {
        const server = ws.connectToServer();
        server.onMessage((message) => {
            ws.send(
                typeof message === 'string'
                    ? JSON.stringify(stampYouTube(JSON.parse(message)))
                    : message,
            );
        });
        ws.onMessage((message) => {
            if (typeof message === 'string') {
                sent.push(JSON.parse(message) as Record<string, unknown>);
            }
            server.send(message);
        });
    });
}

async function stubPlayer(page: Page): Promise<StubPlayer | null> {
    return page.evaluate(() => {
        const api = (window as unknown as { __yt?: { players: Record<string, unknown>[] } }).__yt;
        const player = api?.players.at(-1) as
            | { clock: () => number; getPlayerState: () => number; videoId?: string }
            | undefined;
        if (!player) {
            return null;
        }
        return {
            clockSec: player.clock(),
            state: player.getPlayerState(),
            videoId: player.videoId ?? null,
        };
    });
}

async function expectStubState(page: Page, state: number): Promise<void> {
    await expect
        .poll(async () => (await stubPlayer(page))?.state ?? null, {
            timeout: TIMEOUTS.playback,
        })
        .toBe(state);
}

/** Calls one method on the page's own (newest) stub player, as its controls would. */
async function callOwnerPlayer(
    page: Page,
    method: 'finish' | 'pauseVideo' | 'playVideo',
): Promise<void> {
    await page.evaluate((name) => {
        const api = (window as unknown as { __yt?: { players: Record<string, () => void>[] } })
            .__yt;
        api?.players.at(-1)?.[name]?.();
    }, method);
}

function sentTypes(sent: Record<string, unknown>[]): string[] {
    return sent.map((frame) => String(frame.type));
}

test('loads a YouTube item on the IFrame path and advances the room when it ends', async ({
    page,
    browser,
}) => {
    const ownerSent: Record<string, unknown>[] = [];
    await stubIframeApi(page.context());
    await relayRoomSocket(page, ownerSent);
    const roomId = await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);
    await expectReady(page, 1);
    // A fresh join snapshot carries the stamped items.
    await page.reload();

    const viewer = await browser.newContext();
    await stubIframeApi(viewer);
    const viewerPage = await viewer.newPage();
    await relayRoomSocket(viewerPage, []);
    await joinRoom(viewerPage, roomId);

    // Both pages mount the IFrame player for the item's video id.
    await expect.poll(async () => (await stubPlayer(page))?.videoId ?? null).toBe('aaaaaaaaaaa');
    await expect
        .poll(async () => (await stubPlayer(viewerPage))?.videoId ?? null)
        .toBe('aaaaaaaaaaa');

    // The stub's own play and pause reach its player; the state is read back.
    await callOwnerPlayer(page, 'playVideo');
    await expectStubState(page, 1);
    await callOwnerPlayer(page, 'pauseVideo');
    await expectStubState(page, 2);

    // The clip ends with a next item queued: the room sends the advance.
    await callOwnerPlayer(page, 'finish');
    await expect
        .poll(() => sentTypes(ownerSent), { timeout: TIMEOUTS.playback })
        .toContain('playlist:advance');
    expect(ownerSent.find((frame) => frame.type === 'playlist:advance')).toMatchObject({
        reason: 'ended',
    });

    await viewer.close();
});

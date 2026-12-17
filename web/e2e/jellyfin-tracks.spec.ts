import { type Browser, type Locator, type Page, expect, test } from '@playwright/test';

import { JELLYFIN, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectMedia,
    expectPlaying,
    expectReady,
    joinRoom,
    mediaState,
    recordSocketFrames,
    togglePlayback,
} from './support/helpers';

// The fake Jellyfin movie with two audio languages and text + image
// subtitles (see the fixture server's JF_MOVIE).
const MOVIE = '00000000000000000000000000005000';

function itemPage(id: string): string {
    return `${JELLYFIN.base}/web/#/details?id=${id}`;
}

// Text frames the owner sends over its room socket. Listen before the room opens
// the socket.
async function startOwnedRoom(
    page: Page,
    browser: Browser,
): Promise<{ sent: string[]; viewerPage: Page }> {
    const sent: string[] = [];
    page.on('websocket', (socket) => {
        socket.on('framesent', (frame) => {
            if (typeof frame.payload === 'string' && !frame.payload.includes('vite:')) {
                sent.push(frame.payload);
            }
        });
    });

    const roomId = await createRandomRoom(page);
    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);

    await addMedia(page, itemPage(MOVIE));
    await expectReady(page, 0);
    await expectMedia(viewerPage);
    return { sent, viewerPage };
}

async function playEverywhere(page: Page, viewerPage: Page): Promise<void> {
    await togglePlayback(page);
    await expectPlaying(page);
    await expectPlaying(viewerPage);
}

async function openAudioMenu(page: Page) {
    const settings = page.locator('.skin-settings-menu-trigger');
    await settings.click();
    await page.getByTestId('settings-row-audio').click();
    return page.getByTestId('skin-track-menu');
}

async function captureBeforeSwitch(page: Page, viewerPage: Page, sent: string[]) {
    await expect
        .poll(async () => (await mediaState(page))?.currentTime ?? 0, {
            timeout: TIMEOUTS.playback,
        })
        .toBeGreaterThan(2);
    const sourceBefore = (await mediaState(page))?.src ?? '';
    const viewerSourceBefore = (await mediaState(viewerPage))?.src ?? '';
    return { sentBefore: sent.length, sourceBefore, viewerSourceBefore };
}

async function pickGerman(tracks: Locator, page: Page, sourceBefore: string) {
    await tracks.getByTestId('skin-track-option-German').click();
    await expect(tracks.getByTestId('skin-track-option-German')).toHaveAttribute(
        'aria-checked',
        'true',
        { timeout: TIMEOUTS.ui },
    );
    await expect
        .poll(async () => (await mediaState(page))?.src ?? '', { timeout: TIMEOUTS.playback })
        .not.toBe(sourceBefore);
}

async function expectPlaybackSynced(page: Page, viewerPage: Page): Promise<void> {
    await expect
        .poll(
            async () => {
                const owner = await mediaState(page);
                const room = await mediaState(viewerPage);
                return (
                    owner !== null &&
                    room !== null &&
                    !owner.paused &&
                    owner.currentTime > 0.5 &&
                    Math.abs(owner.currentTime - room.currentTime) < 1.5
                );
            },
            { timeout: TIMEOUTS.playback },
        )
        .toBe(true);
}

interface SwitchSyncContext {
    sent: string[];
    sentBefore: number;
    viewerPage: Page;
    viewerSourceBefore: string;
}

async function expectSwitchSynced({
    sent,
    sentBefore,
    viewerPage,
    viewerSourceBefore,
}: SwitchSyncContext): Promise<void> {
    const afterSwitch = sent.slice(sentBefore);
    expect(afterSwitch.some((frame) => frame.includes('"type":"playback:pause"'))).toBe(false);
    expect(afterSwitch.some((frame) => frame.includes('"type":"playback:play"'))).toBe(false);
    expect(afterSwitch.some((frame) => frame.includes('"type":"viewer:media:preferences"'))).toBe(
        true,
    );
    expect((await mediaState(viewerPage))?.src ?? '').toBe(viewerSourceBefore);
    await expectPlaying(viewerPage);
}

async function openCaptionsMenu(page: Page) {
    await page.locator('[data-menu-back]').click();
    await page.getByTestId('settings-row-captions').click();
    return page.getByTestId('skin-track-menu');
}

interface WireStream {
    id: string;
    src: string;
}

interface WireAudio {
    label: string;
    streams?: WireStream[];
}

// The newest room snapshot's item media lists (`mediaStreams`, `audioTracks`).
function latestItemMedia(frames: string[]): {
    audioTracks: WireAudio[];
    mediaStreams: WireStream[];
} {
    let found: { audioTracks: WireAudio[]; mediaStreams: WireStream[] } | null = null;
    const visit = (value: unknown): void => {
        if (Array.isArray(value)) {
            value.forEach(visit);
            return;
        }
        if (typeof value !== 'object' || value === null) {
            return;
        }
        const record = value as Record<string, unknown>;
        if (Array.isArray(record.audioTracks)) {
            found = {
                audioTracks: record.audioTracks as WireAudio[],
                mediaStreams: (record.mediaStreams ?? []) as WireStream[],
            };
        }
        Object.values(record).forEach(visit);
    };
    for (const frame of frames) {
        if (frame.startsWith('<') && frame.includes('"audioTracks"')) {
            visit(JSON.parse(frame.slice(1)));
        }
    }
    return found ?? { audioTracks: [], mediaStreams: [] };
}

function streamSrc(streams: WireStream[] | undefined, id: string): string {
    const src = streams?.find((stream) => stream.id === id)?.src;
    if (!src) {
        throw new Error(`no ${id} stream in the snapshot`);
    }
    return src;
}

async function pickQuality(page: Page, id: string): Promise<void> {
    await page.locator('.skin-settings-menu-trigger').click();
    await page.getByTestId('settings-row-quality').click();
    await page.getByTestId(`skin-radio-${id}`).click();
}

test('a pinned quality plays the chosen audio track at that quality', async ({ page, browser }) => {
    const frames = recordSocketFrames(page);
    const requests: string[] = [];
    page.on('request', (request) => requests.push(request.url()));
    const { sent, viewerPage } = await startOwnedRoom(page, browser);
    await playEverywhere(page, viewerPage);

    // Pin 720p on the default (English) track: its own 720p master plays.
    const english720 = streamSrc(latestItemMedia(frames).mediaStreams, 'h720');
    await pickQuality(page, 'h720');
    await expect
        .poll(() => requests.some((url) => url.includes(english720)), {
            timeout: TIMEOUTS.playback,
        })
        .toBe(true);
    await expectPlaying(page);

    // The German pick, still at 720p, must play the German 720p master.
    const { sentBefore, sourceBefore, viewerSourceBefore } = await captureBeforeSwitch(
        page,
        viewerPage,
        sent,
    );
    // The menu stays open on the quality list after a pick: back to its root.
    await page.locator('[data-menu-back]').click();
    await page.getByTestId('settings-row-audio').click();
    const tracks = page.getByTestId('skin-track-menu');
    await pickGerman(tracks, page, sourceBefore);
    const german = latestItemMedia(frames).audioTracks.find((track) => track.label === 'German');
    const german720 = streamSrc(german?.streams, 'h720');
    await expect
        .poll(() => requests.some((url) => url.includes(german720)), {
            timeout: TIMEOUTS.playback,
        })
        .toBe(true);
    await expectPlaybackSynced(page, viewerPage);
    await expectSwitchSynced({ sent, sentBefore, viewerPage, viewerSourceBefore });
});

test('switching audio keeps the room playing; image subtitles are refused', async ({
    page,
    browser,
}) => {
    const { sent, viewerPage } = await startOwnedRoom(page, browser);
    await playEverywhere(page, viewerPage);

    // Audio menu: pick the second rendition.
    const tracks = await openAudioMenu(page);

    // Switch to German while playing. The owner's source changes, the room
    // gets no play or pause, and the owner resumes at the room position.
    const { sentBefore, sourceBefore, viewerSourceBefore } = await captureBeforeSwitch(
        page,
        viewerPage,
        sent,
    );
    await pickGerman(tracks, page, sourceBefore);
    await expectPlaybackSynced(page, viewerPage);
    await expectSwitchSynced({ sent, sentBefore, viewerPage, viewerSourceBefore });

    // Subtitles: the text track is selectable, the image track cannot be chosen.
    const captions = await openCaptionsMenu(page);
    await expect(captions.getByTestId('skin-track-option-English')).toBeEnabled({
        timeout: TIMEOUTS.ui,
    });
    await expect(captions.getByTestId('skin-track-option-German PGS')).toBeDisabled();
});

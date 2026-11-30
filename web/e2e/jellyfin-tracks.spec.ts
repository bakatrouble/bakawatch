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

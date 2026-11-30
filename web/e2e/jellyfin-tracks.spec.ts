import { expect, test } from '@playwright/test';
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

test('switching audio keeps the room playing; image subtitles are refused', async ({
    page,
    browser,
}) => {
    // Text frames the owner sends over its room socket. Listen before the
    // room opens the socket.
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
    await togglePlayback(page);
    await expectPlaying(page);
    await expectPlaying(viewerPage);

    // Audio menu: pick the second rendition.
    const settings = page.locator('.skin-settings-menu-trigger');
    await settings.click();
    await page.getByTestId('settings-row-audio').click();
    const tracks = page.getByTestId('skin-track-menu');

    // Switch to German while playing. The owner's source changes, the room
    // gets no play or pause, and the owner resumes at the room position.
    await expect
        .poll(async () => (await mediaState(page))?.currentTime ?? 0, {
            timeout: TIMEOUTS.playback,
        })
        .toBeGreaterThan(2);
    const sourceBefore = (await mediaState(page))?.src ?? '';
    const viewerSourceBefore = (await mediaState(viewerPage))?.src ?? '';
    const sentBefore = sent.length;

    await tracks.getByTestId('skin-track-option-German').click();
    await expect(tracks.getByTestId('skin-track-option-German')).toHaveAttribute(
        'aria-checked',
        'true',
        { timeout: TIMEOUTS.ui },
    );
    await expect
        .poll(async () => (await mediaState(page))?.src ?? '', { timeout: TIMEOUTS.playback })
        .not.toBe(sourceBefore);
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

    const afterSwitch = sent.slice(sentBefore);
    expect(afterSwitch.some((frame) => frame.includes('"type":"playback:pause"'))).toBe(false);
    expect(afterSwitch.some((frame) => frame.includes('"type":"playback:play"'))).toBe(false);
    expect(afterSwitch.some((frame) => frame.includes('"type":"viewer:media:preferences"'))).toBe(
        true,
    );

    // The choice is per viewer: the other page keeps its own source.
    expect((await mediaState(viewerPage))?.src ?? '').toBe(viewerSourceBefore);
    await expectPlaying(viewerPage);

    // Subtitles: the text track is selectable, the image track cannot be chosen.
    await page.locator('[data-menu-back]').click();
    await page.getByTestId('settings-row-captions').click();
    const captions = page.getByTestId('skin-track-menu');
    await expect(captions.getByTestId('skin-track-option-English')).toBeEnabled({
        timeout: TIMEOUTS.ui,
    });
    await expect(captions.getByTestId('skin-track-option-German PGS')).toBeDisabled();
});

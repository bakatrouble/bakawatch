// Player volume and mute persist per device: a change is saved, a reload applies
// it to the media element, and the next item keeps it.
import { type Page, expect, test } from '@playwright/test';

import { JELLYFIN, MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    enterRandomRoom,
    expectMedia,
    expectPlaying,
    expectReady,
    playlistRows,
    togglePlayback,
} from './support/helpers';

/** The room's <video> element state, read in the page. Pierces the hlsjs-video shadow root. */
function videoState(page: Page) {
    return page.evaluate(() => {
        const findVideo = (root: Document | ShadowRoot | Element): HTMLVideoElement | null => {
            const direct = root.querySelector('video');
            if (direct) {
                return direct;
            }
            for (const element of root.querySelectorAll('*')) {
                if (element.shadowRoot) {
                    const found = findVideo(element.shadowRoot);
                    if (found) {
                        return found;
                    }
                }
            }
            return null;
        };
        const video = findVideo(document);
        return video === null ? null : { muted: video.muted, volume: video.volume };
    });
}

/** The device preference values the player saves to localStorage. */
function storedPlayerState(page: Page) {
    return page.evaluate(() => ({
        muted: window.localStorage.getItem('bakawatch.playerMuted'),
        volume: window.localStorage.getItem('bakawatch.playerVolume'),
    }));
}

/** Moves the pointer over the stage so the skin shows its controls. */
async function revealControls(page: Page): Promise<void> {
    const box = await page.locator('.room-stage').boundingBox();
    if (box === null) {
        throw new Error('no stage');
    }
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.move(box.x + box.width / 2 + 4, box.y + box.height / 2 + 4);
}

async function openRoomWithPlayingLong(page: Page): Promise<void> {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    await expectMedia(page);

    // The skin's controls show while the pointer moves over the stage, and the clip
    // has to play for them to appear.
    await togglePlayback(page);
    await expectPlaying(page);
    await revealControls(page);
}

async function lowerVolumeAndMute(page: Page): Promise<void> {
    // Lower the volume with the slider's keys (0.05 a step), then mute.
    await page.getByTestId('skin-mute-button').hover();
    const slider = page.getByTestId('skin-volume-slider').getByRole('slider');
    await slider.focus();
    for (let step = 0; step < 6; step += 1) {
        await slider.press('ArrowDown');
    }
    await page.getByTestId('skin-mute-button').click();
    await expect(page.getByTestId('skin-mute-button')).toHaveAttribute('aria-label', 'Unmute', {
        timeout: TIMEOUTS.ui,
    });
}

async function expectStoredMutedVolume(page: Page): Promise<void> {
    // The element's volumechange saves the choice (the event is asynchronous).
    await expect
        .poll(async () => (await storedPlayerState(page)).muted, {
            timeout: TIMEOUTS.ui,
        })
        .toBe('true');
    expect(Number((await storedPlayerState(page)).volume)).toBeCloseTo(0.7, 1);
}

async function reloadAndExpectMuted(page: Page): Promise<void> {
    // A reload applies the saved state to the element.
    await page.reload();
    await expectMedia(page);
    await expect
        .poll(() => videoState(page), { timeout: TIMEOUTS.ui })
        .toMatchObject({ muted: true });
    const reloaded = await videoState(page);
    expect(reloaded?.volume).toBeCloseTo(0.7, 1);
}

async function expectNextItemKeepsState(page: Page): Promise<void> {
    // The next item of the queue keeps the same state.
    await addMedia(page, MEDIA.short);
    await expectReady(page, 1);
    await playlistRows(page).nth(0).getByTestId('playlist-row-skip').click();
    // oxlint-disable-next-line e2e/no-content-assertions -- the media path identifies which item plays
    await expect(playlistRows(page).nth(0)).toContainText('cors/short.webm', {
        timeout: TIMEOUTS.ui,
    });
    await expectMedia(page);
    await expect
        .poll(() => videoState(page), { timeout: TIMEOUTS.ui })
        .toMatchObject({ muted: true });
    const next = await videoState(page);
    expect(next?.volume).toBeCloseTo(0.7, 1);
}

test('volume and mute are saved per device and applied after a reload and to the next item', async ({
    page,
}) => {
    await openRoomWithPlayingLong(page);
    await lowerVolumeAndMute(page);
    await expectStoredMutedVolume(page);
    await reloadAndExpectMuted(page);
    await expectNextItemKeepsState(page);
});

// The fake Jellyfin movie (see the fixture server's JF_MOVIE): its master.m3u8
// goes through the HLS path (hlsjs-video), unlike the plain .webm fixtures
// above, which play through a native <video> with no wrapper.
const JF_MOVIE = '00000000000000000000000000005000';

function jellyfinItemPage(id: string): string {
    return `${JELLYFIN.base}/web/#/details?id=${id}`;
}

async function seedMutedDevicePreference(page: Page): Promise<void> {
    // A device preference saved before this session (e.g. from an earlier
    // mute) is applied directly to the HLS path's inner <video>, bypassing
    // the <hlsjs-video> wrapper the skin's own mute button acts on; the
    // wrapper's "muted" attribute must still reflect reality, or toggling it
    // back is a no-op.
    await page.goto('/');
    await page.evaluate(() => {
        window.localStorage.setItem('bakawatch.playerMuted', 'true');
        window.localStorage.setItem('bakawatch.playerVolume', '1');
    });
}

async function openMutedHlsItem(page: Page): Promise<void> {
    await enterRandomRoom(page);
    await addMedia(page, jellyfinItemPage(JF_MOVIE));
    await expectReady(page, 0);
    await expectMedia(page);
    await togglePlayback(page);
    await expectPlaying(page);
}

async function expectMutedVideo(page: Page, muted: boolean): Promise<void> {
    await expect.poll(() => videoState(page), { timeout: TIMEOUTS.ui }).toMatchObject({ muted });
}

async function unmuteAndExpect(page: Page): Promise<void> {
    await revealControls(page);
    await page.getByTestId('skin-mute-button').click();
    await expect(page.getByTestId('skin-mute-button')).toHaveAttribute('aria-label', 'Mute', {
        timeout: TIMEOUTS.ui,
    });
    await expectMutedVideo(page, false);
}

test('an HLS item that loads already muted by device preference still unmutes', async ({
    page,
}) => {
    await seedMutedDevicePreference(page);
    await openMutedHlsItem(page);
    await expectMutedVideo(page, true);
    await unmuteAndExpect(page);
});

// Player volume and mute persist per device: a change is saved, a reload applies
// it to the media element, and the next item keeps it.
import { expect, test } from '@playwright/test';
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
function videoState(page: Parameters<typeof expectMedia>[0]) {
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
        return video === null ? null : { volume: video.volume, muted: video.muted };
    });
}

test('volume and mute are saved per device and applied after a reload and to the next item', async ({
    page,
}) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    await expectMedia(page);

    // The skin's controls show while the pointer moves over the stage, and the clip
    // has to play for them to appear.
    await togglePlayback(page);
    await expectPlaying(page);
    await revealControls(page);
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

    // The element's volumechange saves the choice (the event is asynchronous).
    const stored = () =>
        page.evaluate(() => ({
            volume: window.localStorage.getItem('bakawatch.playerVolume'),
            muted: window.localStorage.getItem('bakawatch.playerMuted'),
        }));
    await expect.poll(async () => (await stored()).muted, { timeout: TIMEOUTS.ui }).toBe('true');
    expect(Number((await stored()).volume)).toBeCloseTo(0.7, 1);

    // A reload applies the saved state to the element.
    await page.reload();
    await expectMedia(page);
    await expect
        .poll(() => videoState(page), { timeout: TIMEOUTS.ui })
        .toMatchObject({ muted: true });
    const reloaded = await videoState(page);
    expect(reloaded?.volume).toBeCloseTo(0.7, 1);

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
});

// The fake Jellyfin movie (see the fixture server's JF_MOVIE): its master.m3u8
// goes through the HLS path (hlsjs-video), unlike the plain .webm fixtures
// above, which play through a native <video> with no wrapper.
const JF_MOVIE = '00000000000000000000000000005000';

function jellyfinItemPage(id: string): string {
    return `${JELLYFIN.base}/web/#/details?id=${id}`;
}

test('an HLS item that loads already muted by device preference still unmutes', async ({
    page,
}) => {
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
    await enterRandomRoom(page);
    await addMedia(page, jellyfinItemPage(JF_MOVIE));
    await expectReady(page, 0);
    await expectMedia(page);
    await togglePlayback(page);
    await expectPlaying(page);
    await expect
        .poll(() => videoState(page), { timeout: TIMEOUTS.ui })
        .toMatchObject({
            muted: true,
        });

    await revealControls(page);
    await page.getByTestId('skin-mute-button').click();
    await expect(page.getByTestId('skin-mute-button')).toHaveAttribute('aria-label', 'Mute', {
        timeout: TIMEOUTS.ui,
    });
    await expect
        .poll(() => videoState(page), { timeout: TIMEOUTS.ui })
        .toMatchObject({
            muted: false,
        });
});

/** Moves the pointer over the stage so the skin shows its controls. */
async function revealControls(page: Parameters<typeof expectMedia>[0]): Promise<void> {
    const box = await page.locator('.room-stage').boundingBox();
    if (box === null) {
        throw new Error('no stage');
    }
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.move(box.x + box.width / 2 + 4, box.y + box.height / 2 + 4);
}

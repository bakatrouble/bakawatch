// Player volume and mute persist per device: a change is saved, a reload applies
// it to the media element, and the next item keeps it.
import { expect, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectMedia,
    expectPlaying,
    expectReady,
    playlistRows,
    togglePlayback,
} from './support/helpers';

/** The room's <video> element state, read in the page. */
function videoState(page: Parameters<typeof expectMedia>[0]) {
    return page.evaluate(() => {
        const video = document.querySelector('video');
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
    await page.getByRole('button', { name: 'Mute' }).hover();
    const slider = page.getByRole('slider', { name: 'Volume' });
    await slider.focus();
    for (let step = 0; step < 6; step += 1) {
        await slider.press('ArrowDown');
    }
    await page.getByRole('button', { name: 'Mute' }).click();
    await expect(page.getByRole('button', { name: 'Unmute' })).toBeVisible({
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
    await playlistRows(page).nth(0).getByLabel('skip').click();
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

/** Moves the pointer over the stage so the skin shows its controls. */
async function revealControls(page: Parameters<typeof expectMedia>[0]): Promise<void> {
    const box = await page.locator('.room-stage').boundingBox();
    if (box === null) {
        throw new Error('no stage');
    }
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.move(box.x + box.width / 2 + 4, box.y + box.height / 2 + 4);
}

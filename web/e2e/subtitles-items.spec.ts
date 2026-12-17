// Subtitle state across items whose track sets differ: a second track picked on one item
// is followed (or dropped) on the next, a pick on a reordered list is restored, and the cue
// drawn at a boundary is the cue active at that time. Fixture episodes: Swapped lists Spanish
// (default) before English, Lean has English only, Mixed has Spanish and French (see
// support/jellyfin-fixture.js). Pilot is the usual English + Spanish item.
import { type Page, expect, test } from '@playwright/test';

import { TIMEOUTS } from './support/config';
import { createRandomRoom } from './support/helpers';
import {
    LEAN,
    MEDIA_SELECTOR,
    MIXED,
    PILOT,
    SWAPPED,
    addEpisodes,
    chooseSpanishCaptions,
    drawnSubtitleText,
    expectDefaultCaption,
    pickSecondTrack,
    showingTracks,
    skipTo,
    startAndPause,
    trackMode,
} from './support/subtitle-helpers';

/** Seek the paused media element to `seconds` and wait for the engine to report it. */
async function seekPaused(page: Page, seconds: number): Promise<void> {
    await page.evaluate(
        ([selector, at]) => {
            const media = document.querySelector<HTMLMediaElement>(selector);
            if (!media) {
                throw new Error('no media element');
            }
            media.currentTime = at;
        },
        [MEDIA_SELECTOR, seconds] as const,
    );
    await expect
        .poll(
            () =>
                page.evaluate(
                    (selector) => document.querySelector<HTMLMediaElement>(selector)?.seeking,
                    MEDIA_SELECTOR,
                ),
            { timeout: TIMEOUTS.playback },
        )
        .toBe(false);
}

test('a second track picked on Pilot follows the viewer across item track-set changes', async ({
    page,
}) => {
    await createRandomRoom(page);
    await addEpisodes(page, [PILOT, SWAPPED, LEAN, MIXED]);
    await expectDefaultCaption(page);
    await startAndPause(page);
    await chooseSpanishCaptions(page);
    await pickSecondTrack(page, 'English');
    await expect
        .poll(() => trackMode(page, 'English'), { timeout: TIMEOUTS.playback })
        .toBe('hidden');

    // Swapped: Spanish comes first in the list, English second. The primary follows the
    // language; the second track is the same English pick, drawn from the hidden track.
    await skipTo(page, SWAPPED);
    await expect
        .poll(() => showingTracks(page), { timeout: TIMEOUTS.playback })
        .toEqual(['Spanish']);
    await expect
        .poll(() => trackMode(page, 'English'), { timeout: TIMEOUTS.playback })
        .toBe('hidden');
    await expect
        .poll(async () => (await drawnSubtitleText(page)).join('|'), { timeout: TIMEOUTS.playback })
        .toMatch(/Uno/);
    await expect
        .poll(async () => (await drawnSubtitleText(page)).join('|'), { timeout: TIMEOUTS.playback })
        .toMatch(/Alpha/);

    // Lean has English only: the Spanish primary has no track here, so the item default plays,
    // and the second pick now names the primary, which is drawn once, not twice.
    await skipTo(page, LEAN);
    await expect
        .poll(() => showingTracks(page), { timeout: TIMEOUTS.playback })
        .toEqual(['English']);
    await expect
        .poll(
            async () =>
                (await drawnSubtitleText(page)).filter((text) => text.includes('Alpha')).length,
            {
                timeout: TIMEOUTS.playback,
            },
        )
        .toBe(1);

    // Mixed has Spanish and French: the Spanish pick comes back; English is not on this item.
    await skipTo(page, MIXED);
    await expect
        .poll(() => showingTracks(page), { timeout: TIMEOUTS.playback })
        .toEqual(['Spanish']);
    await expect
        .poll(() => trackMode(page, 'English'), { timeout: TIMEOUTS.playback })
        .toBeUndefined();
    await expect
        .poll(async () => (await drawnSubtitleText(page)).join('|'), { timeout: TIMEOUTS.playback })
        .not.toMatch(/Alpha/);
});

test('a pick on an item with reordered tracks is restored after a reload', async ({ page }) => {
    await createRandomRoom(page);
    await addEpisodes(page, [SWAPPED]);
    await expect
        .poll(() => showingTracks(page), { timeout: TIMEOUTS.playback })
        .toEqual(['Spanish']);
    await startAndPause(page);
    // The list is Spanish (default) then English; pick English, the second entry in the list.
    await expect
        .poll(() => showingTracks(page), { timeout: TIMEOUTS.playback })
        .toEqual(['Spanish']);
    await page.getByTestId('skin-settings-trigger').click();
    await page.getByTestId('settings-row-captions').click();
    await page.getByTestId('skin-track-option-English').click();
    await expect
        .poll(() => showingTracks(page), { timeout: TIMEOUTS.playback })
        .toEqual(['English']);

    await page.reload();
    await expect
        .poll(() => showingTracks(page), { timeout: TIMEOUTS.playback })
        .toEqual(['English']);
});

test('the cue drawn at a boundary is the one active at that time', async ({ page }) => {
    await createRandomRoom(page);
    await addEpisodes(page, [LEAN]);
    await expectDefaultCaption(page);
    await startAndPause(page);

    // Lean's English cues: Alpha 0-2 s, Beta 2-5 s.
    await seekPaused(page, 1.9);
    await expect
        .poll(async () => (await drawnSubtitleText(page)).join('|'), { timeout: TIMEOUTS.playback })
        .toMatch(/Alpha/);
    await expect
        .poll(async () => (await drawnSubtitleText(page)).join('|'), { timeout: TIMEOUTS.playback })
        .not.toMatch(/Beta/);

    // At exactly 2.0 s Chromium still lists the ending cue as active (end-instant inclusive), so
    // the first clean position after the boundary is 2.01 s; the overlay mirrors that list as is.
    await seekPaused(page, 2.01);
    await expect
        .poll(async () => (await drawnSubtitleText(page)).join('|'), { timeout: TIMEOUTS.playback })
        .toMatch(/Beta/);
    await expect
        .poll(async () => (await drawnSubtitleText(page)).join('|'), { timeout: TIMEOUTS.playback })
        .not.toMatch(/Alpha/);
});

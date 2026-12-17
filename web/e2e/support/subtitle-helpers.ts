// Shared helpers for the subtitle specs: track lists read from the media element, the skin's
// menus, and the playlist. The fixture episodes are in support/jellyfin-fixture.js.
import { type Page, expect } from '@playwright/test';

import { JELLYFIN, TIMEOUTS } from './config';
import { addMedia, expectReady, playlistRows } from './helpers';

export const PILOT = '00000000000000000000000000001000';
export const SECOND = '00000000000000000000000000001001';
export const SWAPPED = '00000000000000000000000000001005';
export const LEAN = '00000000000000000000000000001006';
export const MIXED = '00000000000000000000000000001007';

export function episodeUrl(id: string): string {
    return `${JELLYFIN.base}/web/#/details?id=${id}`;
}

// The HLS path renders <hlsjs-video> (a custom element with the real <video>
// in its shadow root), so both tags are the same media surface here.
export const MEDIA_SELECTOR = 'video, hlsjs-video';

/** Drop focus from the add form so the player hotkeys apply. */
export async function blurActive(page: Page): Promise<void> {
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
}

/** Labels of the text tracks the media element is showing right now. */
export function showingTracks(page: Page): Promise<string[]> {
    return page.evaluate((selector) => {
        const media = document.querySelector<HTMLMediaElement>(selector);
        if (!media) {
            return [];
        }
        return [...media.textTracks]
            .filter((track) => track.mode === 'showing')
            .map((track) => track.label);
    }, MEDIA_SELECTOR);
}

/** Number of text tracks the media element carries. */
export function trackCount(page: Page): Promise<number> {
    return page.evaluate(
        (selector) => document.querySelector<HTMLMediaElement>(selector)?.textTracks.length ?? 0,
        MEDIA_SELECTOR,
    );
}

/** Paused state, position and source of the media surface (hls.js plays through MSE). */
export function mediaInfo(
    page: Page,
): Promise<{ paused: boolean; currentTime: number; src: string } | null> {
    return page.evaluate((selector) => {
        const media = document.querySelector<HTMLMediaElement>(selector);
        return media
            ? { currentTime: media.currentTime, paused: media.paused, src: media.currentSrc }
            : null;
    }, MEDIA_SELECTOR);
}

/** Wait for the item's tracks to arrive and the default one to show. */
export async function expectDefaultCaption(page: Page): Promise<void> {
    await expect.poll(() => trackCount(page), { timeout: TIMEOUTS.playback }).toBeGreaterThan(0);
    await expect
        .poll(() => showingTracks(page), { timeout: TIMEOUTS.playback })
        .toEqual(['English']);
}

/**
 * Play/pause through the skin's own hotkey (the click layer can sit under an
 * open bar). The room badge is the shared state the player converges to, so
 * waiting for it keeps a stale snapshot from flipping the next press.
 */
export async function togglePaused(page: Page, paused: boolean): Promise<void> {
    await blurActive(page);
    await page.keyboard.press('k');
    // The badge is an icon now; its state is in the label.
    await expect(page.locator('.room-header-playback-badge')).toHaveAttribute(
        'aria-label',
        paused ? 'Paused' : 'Playing',
        { timeout: TIMEOUTS.playback },
    );
    await expect
        .poll(async () => (await mediaInfo(page))?.paused, { timeout: TIMEOUTS.playback })
        .toBe(paused);
}

/** The skin hides its control bar until playback has started once. */
export async function startAndPause(page: Page): Promise<void> {
    await togglePaused(page, false);
    // Playback actually starting is what reveals the skin's control bar.
    await expect
        .poll(async () => (await mediaInfo(page))?.currentTime ?? 0, { timeout: TIMEOUTS.playback })
        .toBeGreaterThan(0);
    await togglePaused(page, true);
}

export async function addEpisodes(page: Page, ids: string[]): Promise<void> {
    for (const [index, id] of ids.entries()) {
        await addMedia(page, episodeUrl(id));
        await expectReady(page, index);
        await expect(playlistRows(page).nth(index)).toContainText(`id=${id}`);
    }
}

/** Choose Spanish from the player skin's own menu. */
export async function chooseSpanishCaptions(page: Page): Promise<void> {
    await page.getByTestId('skin-settings-trigger').click();
    await page.getByTestId('settings-row-captions').click();
    await page.getByTestId('skin-track-option-Spanish').click();
    await expect
        .poll(() => showingTracks(page), { timeout: TIMEOUTS.playback })
        .toEqual(['Spanish']);
}

/** The track's text-track mode on the media element (undefined when it has no such track). */
export function trackMode(page: Page, label: string): Promise<string | undefined> {
    return page.evaluate(
        ([selector, wanted]) =>
            [...(document.querySelector<HTMLMediaElement>(selector)?.textTracks ?? [])].find(
                (track) => track.label === wanted,
            )?.mode,
        [MEDIA_SELECTOR, label] as const,
    );
}

export async function pickSecondTrack(page: Page, label: string): Promise<void> {
    // Open the menu on its root list: a menu left on a submenu is closed and reopened.
    const trigger = page.getByTestId('skin-settings-trigger');
    if ((await trigger.getAttribute('aria-expanded')) === 'true') {
        await trigger.click();
    }
    await trigger.click();
    await page.getByTestId('settings-row-second').click();
    await page.getByTestId(`skin-track-option-${label}`).click();
}

/** Text of every subtitle box the overlays currently draw. */
export function drawnSubtitleText(page: Page): Promise<string[]> {
    return page.evaluate(() =>
        [...document.querySelectorAll<HTMLElement>('.skin-subtitles-box')].map(
            (el) => el.textContent ?? '',
        ),
    );
}

/** Advance to the next playlist row and wait until it is the one playing (by id). */
export async function skipTo(page: Page, id: string): Promise<void> {
    await page.getByTestId('playlist-row-skip').click();
    await expect
        .poll(async () => (await playlistRows(page).first().textContent()) ?? '', {
            timeout: TIMEOUTS.ui,
        })
        .toContain(`id=${id}`);
}

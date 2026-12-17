// Subtitle state: turning captions off keeps them off through
// play/pause, seeks and a reload, and a chosen language carries to the next
// item. The fixture Jellyfin episodes carry a default English subtitle track
// and a Spanish one (see support/fixture-server.js).
import { type Page, expect, test } from '@playwright/test';

import { JELLYFIN, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, expectReady, playlistRows } from './support/helpers';

const PILOT = '00000000000000000000000000001000';
const SECOND = '00000000000000000000000000001001';

function episodeUrl(id: string): string {
    return `${JELLYFIN.base}/web/#/details?id=${id}`;
}

/** Drop focus from the add form so the player hotkeys apply. */
async function blurActive(page: Page): Promise<void> {
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
}

// The HLS path renders <hlsjs-video> (a custom element with the real <video>
// in its shadow root), so both tags are the same media surface here.
const MEDIA_SELECTOR = 'video, hlsjs-video';

/** Labels of the text tracks the media element is showing right now. */
function showingTracks(page: Page): Promise<string[]> {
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
function trackCount(page: Page): Promise<number> {
    return page.evaluate(
        (selector) => document.querySelector<HTMLMediaElement>(selector)?.textTracks.length ?? 0,
        MEDIA_SELECTOR,
    );
}

/** Paused state, position and source of the media surface (hls.js plays through MSE). */
function mediaInfo(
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
async function expectDefaultCaption(page: Page): Promise<void> {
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
async function togglePaused(page: Page, paused: boolean): Promise<void> {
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
async function startAndPause(page: Page): Promise<void> {
    await togglePaused(page, false);
    // Playback actually starting is what reveals the skin's control bar.
    await expect
        .poll(async () => (await mediaInfo(page))?.currentTime ?? 0, { timeout: TIMEOUTS.playback })
        .toBeGreaterThan(0);
    await togglePaused(page, true);
}

async function addEpisodes(page: Page, ids: string[]): Promise<void> {
    for (const [index, id] of ids.entries()) {
        await addMedia(page, episodeUrl(id));
        await expectReady(page, index);
        await expect(playlistRows(page).nth(index)).toContainText(`id=${id}`);
    }
}

/** Turn the applied default caption off and check the list is empty. */
async function turnCaptionsOff(page: Page): Promise<void> {
    const captionsButton = page.getByTestId('skin-captions-toggle');
    await expect(captionsButton).toBeVisible({ timeout: TIMEOUTS.playback });
    await captionsButton.click();
    await expect.poll(() => showingTracks(page)).toEqual([]);
}

/** Play/pause several times and seek; nothing turns captions back on. */
async function expectCaptionsStayOffThroughPlay(page: Page): Promise<void> {
    for (let round = 0; round < 3; round += 1) {
        await togglePaused(page, false);
        await togglePaused(page, true);
        await expect.poll(() => showingTracks(page)).toEqual([]);
    }
    await page.keyboard.press('ArrowRight');
    await expect
        .poll(async () => (await mediaInfo(page))?.currentTime ?? 0, {
            timeout: TIMEOUTS.playback,
        })
        .toBeGreaterThan(8);
    await expect.poll(() => showingTracks(page)).toEqual([]);
}

/** The item's preference does not carry a stale track into the reload. */
async function expectCaptionsOffAfterReload(page: Page): Promise<void> {
    await page.reload();
    await expect.poll(() => trackCount(page), { timeout: TIMEOUTS.playback }).toBeGreaterThan(0);
    await expect.poll(() => showingTracks(page)).toEqual([]);
    await togglePaused(page, false);
    await expect
        .poll(async () => (await mediaInfo(page))?.currentTime ?? 0, { timeout: TIMEOUTS.playback })
        .toBeGreaterThan(0);
    await expect.poll(() => showingTracks(page)).toEqual([]);
}

/** The next item has a default track of its own; the stored off state wins. */
async function expectNextItemKeepsCaptionsOff(page: Page): Promise<void> {
    const previousSrc = (await mediaInfo(page))?.src;
    await page.getByTestId('playlist-row-skip').click();
    await expect
        .poll(async () => (await playlistRows(page).first().textContent()) ?? '', {
            timeout: TIMEOUTS.ui,
        })
        .toContain(`id=${SECOND}`);
    await expect
        .poll(async () => (await mediaInfo(page))?.src, { timeout: TIMEOUTS.playback })
        .not.toBe(previousSrc);
    await expect.poll(() => trackCount(page), { timeout: TIMEOUTS.playback }).toBeGreaterThan(0);
    // A negative assertion needs a window: give the item's own selection time
    // to be applied before checking that nothing turned captions back on.
    await page.waitForTimeout(750);
    await expect.poll(() => showingTracks(page)).toEqual([]);
}

/** Choose Spanish from the player skin's own menu. */
async function chooseSpanishCaptions(page: Page): Promise<void> {
    await page.getByTestId('skin-settings-trigger').click();
    await page.getByTestId('settings-row-captions').click();
    await page.getByTestId('skin-track-option-Spanish').click();
    await expect
        .poll(() => showingTracks(page), { timeout: TIMEOUTS.playback })
        .toEqual(['Spanish']);
}

test('subtitles turned off stay off through play/pause, seeks and a reload', async ({ page }) => {
    await createRandomRoom(page);
    await addEpisodes(page, [PILOT, SECOND]);
    await expectDefaultCaption(page);
    await startAndPause(page);
    await turnCaptionsOff(page);
    await expectCaptionsStayOffThroughPlay(page);
    await expectCaptionsOffAfterReload(page);
    await expectNextItemKeepsCaptionsOff(page);
});

test('the next item starts with the subtitle language the viewer chose', async ({ page }) => {
    await createRandomRoom(page);
    await addEpisodes(page, [PILOT, SECOND]);
    await expectDefaultCaption(page);
    await startAndPause(page);
    // The player skin's own menu (the sidebar has a Settings dialog too).
    await chooseSpanishCaptions(page);
    await page.getByTestId('playlist-row-skip').click();
    await expect
        .poll(async () => (await playlistRows(page).first().textContent()) ?? '', {
            timeout: TIMEOUTS.ui,
        })
        .toContain(`id=${SECOND}`);
    // The chosen language wins over the item's English default.
    await expect
        .poll(() => showingTracks(page), { timeout: TIMEOUTS.playback })
        .toEqual(['Spanish']);
});

/** The track's text-track mode on the media element (undefined when it has no such track). */
function trackMode(page: Page, label: string): Promise<string | undefined> {
    return page.evaluate(
        ([selector, wanted]) =>
            [...(document.querySelector<HTMLMediaElement>(selector)?.textTracks ?? [])].find(
                (track) => track.label === wanted,
            )?.mode,
        [MEDIA_SELECTOR, label] as const,
    );
}

async function pickSecondTrack(page: Page, label: string): Promise<void> {
    // Open the menu on its root list: a menu left on a submenu is closed and reopened.
    const trigger = page.getByTestId('skin-settings-trigger');
    if ((await trigger.getAttribute('aria-expanded')) === 'true') {
        await trigger.click();
    }
    await trigger.click();
    await page.getByTestId('settings-row-second').click();
    await page.getByTestId(`skin-track-option-${label}`).click();
}

test('a second subtitle track is kept hidden beside the primary one, and Off clears it', async ({
    page,
}) => {
    await createRandomRoom(page);
    await addEpisodes(page, [PILOT, SECOND]);
    await expectDefaultCaption(page);
    await startAndPause(page);
    await chooseSpanishCaptions(page);

    await pickSecondTrack(page, 'English');
    await expect
        .poll(() => trackMode(page, 'English'), { timeout: TIMEOUTS.playback })
        .toBe('hidden');
    // The primary track keeps showing; the second one never shows natively.
    await expect
        .poll(() => showingTracks(page), { timeout: TIMEOUTS.playback })
        .toEqual(['Spanish']);

    await pickSecondTrack(page, 'Off');
    await expect
        .poll(() => trackMode(page, 'English'), { timeout: TIMEOUTS.playback })
        .toBe('disabled');
    await expect
        .poll(() => showingTracks(page), { timeout: TIMEOUTS.playback })
        .toEqual(['Spanish']);
});

/** The media element's box on screen, and the centre of the subtitle box showing `text`. */
// Where the boxes sit is the behaviour under test (the setting moves them), so the layout is read.
// eslint-disable-next-line no-restricted-properties -- where the boxes sit is what the setting changes
function boxPositions(page: Page, texts: readonly string[]): Promise<number[] | null> {
    return page.evaluate(
        ([selector, wanted]) => {
            // eslint-disable-next-line no-restricted-properties -- where the boxes sit is what the setting changes
            const video = document.querySelector(selector)?.getBoundingClientRect();
            if (!video) {
                return null;
            }
            return wanted.map((text) => {
                const box = [...document.querySelectorAll<HTMLElement>('.skin-subtitles-box')].find(
                    (el) => el.textContent?.includes(text),
                );
                if (!box) {
                    return -1;
                }
                // eslint-disable-next-line no-restricted-properties -- where the boxes sit is what the setting changes
                const rect = box.getBoundingClientRect();
                return (rect.top + rect.height / 2 - video.top) / video.height;
            });
        },
        [MEDIA_SELECTOR, texts] as const,
    );
}

async function setSecondPosition(page: Page, label: 'Top' | 'Bottom'): Promise<void> {
    // Open the menu on its root list: a menu left on a submenu is closed and reopened.
    const trigger = page.getByTestId('skin-settings-trigger');
    if ((await trigger.getAttribute('aria-expanded')) === 'true') {
        await trigger.click();
    }
    await trigger.click();
    await page.getByTestId('settings-row-subtitle-style').click();
    await page.getByTestId(`subtitle-second-${label.toLowerCase()}`).click();
    await page.keyboard.press('Escape');
}

// Fixture cues: 'Hello' is the English track (the second one here), 'Hola' the Spanish primary.
/** Text of every subtitle box the overlays currently draw. */
function drawnSubtitleText(page: Page): Promise<string[]> {
    return page.evaluate(() =>
        [...document.querySelectorAll<HTMLElement>('.skin-subtitles-box')].map(
            (el) => el.textContent ?? '',
        ),
    );
}

test('the second subtitle track carries over to the next item', async ({ page }) => {
    await createRandomRoom(page);
    await addEpisodes(page, [PILOT, SECOND]);
    await expectDefaultCaption(page);
    await startAndPause(page);
    await chooseSpanishCaptions(page);
    await pickSecondTrack(page, 'English');
    await expect
        .poll(() => trackMode(page, 'English'), { timeout: TIMEOUTS.playback })
        .toBe('hidden');

    await page.getByTestId('playlist-row-skip').click();
    await expect
        .poll(async () => (await playlistRows(page).first().textContent()) ?? '', {
            timeout: TIMEOUTS.ui,
        })
        .toContain(`id=${SECOND}`);
    await expect.poll(() => trackCount(page), { timeout: TIMEOUTS.playback }).toBeGreaterThan(0);
    // The primary keeps its carried-over language; the second track is the same pick on the new item.
    await expect
        .poll(() => showingTracks(page), { timeout: TIMEOUTS.playback })
        .toEqual(['Spanish']);
    await expect
        .poll(() => trackMode(page, 'English'), { timeout: TIMEOUTS.playback })
        .toBe('hidden');
    // Rendered, not only stored: the English cue ('Hello') is drawn above the Spanish one.
    await expect
        .poll(async () => (await drawnSubtitleText(page)).some((text) => text.includes('Hello')), {
            timeout: TIMEOUTS.playback,
        })
        .toBe(true);
});

test('Top is the top of the player and Bottom stacks under the primary', async ({ page }) => {
    await createRandomRoom(page);
    await addEpisodes(page, [PILOT, SECOND]);
    await expectDefaultCaption(page);
    await startAndPause(page);
    await chooseSpanishCaptions(page);
    await pickSecondTrack(page, 'English');
    const positions = () => boxPositions(page, ['Hello', 'Hola']);

    await setSecondPosition(page, 'Top');
    await expect
        .poll(
            async () => {
                const [second, primary] = (await positions()) ?? [];
                return (
                    second !== undefined &&
                    primary !== undefined &&
                    second < 0.3 &&
                    primary > second
                );
            },
            { timeout: TIMEOUTS.ui },
        )
        .toBe(true);

    await setSecondPosition(page, 'Bottom');
    await expect
        .poll(
            async () => {
                const [second, primary] = (await positions()) ?? [];
                return second !== undefined && primary !== undefined && second > primary;
            },
            { timeout: TIMEOUTS.ui },
        )
        .toBe(true);
});

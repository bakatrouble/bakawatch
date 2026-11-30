// Two co-hosts press the same play/pause button at nearly the same moment.
// The room must settle on one state, write one action-log entry per real
// transition, and no client may re-send a command in reaction to a remote
// apply (the echo guard).
import {
    type Browser,
    type BrowserContext,
    type Page,
    type WebSocketRoute,
    expect,
    test,
} from '@playwright/test';

import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectMedia,
    expectReady,
    joinRoom,
    mediaState,
    togglePlayback,
} from './support/helpers';

// The viewer strip of one page (the room sidebar's viewers section).
function viewers(page: Page) {
    return page.getByTestId('room-viewers');
}

// The row this page's own viewer entry is (the row with the "You" dot).
function selfRow(page: Page) {
    return viewers(page)
        .getByTestId('room-presence-row')
        .filter({ has: page.getByTestId('room-presence-self') });
}

// The display name this page's own row shows.
async function ownName(page: Page): Promise<string> {
    const name = selfRow(page).getByTestId('room-presence-name');
    await expect(name).toHaveCount(1, { timeout: TIMEOUTS.ui });
    return ((await name.textContent()) ?? '').trim();
}

function actionsFor(page: Page, name: string) {
    return viewers(page).getByTestId(`room-presence-actions-${name}`);
}

/** Count the `playback:*` frames this page sent over its room socket. */
function trackSentPlayback(page: Page): string[] {
    const sent: string[] = [];
    page.on('websocket', (socket) => {
        socket.on('framesent', (event) => {
            const payload = typeof event.payload === 'string' ? event.payload : '';
            if (payload.includes('"type":"playback:')) {
                sent.push(payload);
            }
        });
    });
    return sent;
}

/** Action-log rows of the given kind on the owner's Logs tab. */
async function logRows(page: Page, kind: 'playback:pause' | 'playback:unpause'): Promise<number> {
    return page.getByTestId('action-log').getByTestId(`room-log-entry-${kind}`).count();
}

/**
 * Hold the room frames a page receives until `release()`. Two presses "at the
 * same time" only test a race if both read the state from before either press
 * was applied. Without the hold, the second page's click can run after the
 * first press has already reached it, so that click reads the new state and
 * toggles the other way. Call before the page opens the room socket.
 */
interface FrameHold {
    hold: () => void;
    release: () => void;
    sent: string[];
}

async function holdRoomFrames(page: Page): Promise<FrameHold> {
    let held = false;
    const pending: (() => void)[] = [];
    // The playback frames this page sends. A routed socket does not emit the
    // page's framesent events, so the route records them instead.
    const sent: string[] = [];
    await page.routeWebSocket(/\/api\/ws/, (ws: WebSocketRoute) => {
        const server = ws.connectToServer();
        ws.onMessage((message) => {
            if (typeof message === 'string' && message.includes('"type":"playback:')) {
                sent.push(message);
            }
            server.send(message);
        });
        server.onMessage((message) => {
            if (held) {
                pending.push(() => ws.send(message));
            } else {
                ws.send(message);
            }
        });
    });
    return {
        hold() {
            held = true;
        },
        release() {
            held = false;
            for (const send of pending.splice(0)) {
                send();
            }
        },
        sent,
    };
}

/**
 * One play/pause press through the player's `k` shortcut, which acts on
 * keydown. The click layer waits out a double-click window (350 ms) before it
 * toggles, and a second click inside that window is read as a double click
 * (fullscreen), so clicks cannot be spaced reliably under load.
 */
function pressPlayPause(page: Page) {
    return page.keyboard.press('k');
}

async function expectPausedState(target: Page, paused: boolean): Promise<void> {
    await expect
        .poll(async () => (await mediaState(target))?.paused ?? !paused, {
            timeout: TIMEOUTS.playback,
        })
        .toBe(paused);
}

async function openOwnerRoom(page: Page): Promise<string> {
    const roomId = await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    return roomId;
}

async function promoteToCohost(page: Page, otherPage: Page): Promise<void> {
    const otherName = await ownName(otherPage);
    await actionsFor(page, otherName).click();
    await page.getByTestId('room-presence-role-cohost').click();
    await expect(otherPage.getByTestId('playlist-media-url-input')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await page.keyboard.press('Escape');
    // The owner's Logs tab stays open for the rest of the run.
    await page.getByTestId('room-sidebar-tab-logs').click();
}

async function addCohost(
    page: Page,
    browser: Browser,
    roomId: string,
): Promise<{ other: BrowserContext; otherFrames: FrameHold; otherPage: Page }> {
    const other = await browser.newContext();
    const otherPage = await other.newPage();
    const otherFrames = await holdRoomFrames(otherPage);
    await joinRoom(otherPage, roomId);
    await promoteToCohost(page, otherPage);
    return { other, otherFrames, otherPage };
}

async function startPlayback(page: Page, otherPage: Page): Promise<void> {
    await expectMedia(page);
    await expectMedia(otherPage);
    await pressPlayPause(page);
    // Both elements follow the owner's start.
    await expectPausedState(otherPage, false);
}

async function openRace(page: Page, browser: Browser) {
    const ownerSent = trackSentPlayback(page);
    const roomId = await openOwnerRoom(page);
    const { other, otherFrames, otherPage } = await addCohost(page, browser, roomId);
    await startPlayback(page, otherPage);
    return { other, otherFrames, otherPage, otherSent: otherFrames.sent, ownerSent };
}

interface PressTogetherOptions {
    otherFrames: FrameHold;
    otherPage: Page;
    otherSent: string[];
    ownerSent: string[];
    page: Page;
}

async function pressTogether({
    otherFrames,
    otherPage,
    otherSent,
    ownerSent,
    page,
}: PressTogetherOptions): Promise<void> {
    // Two presses "at the same time" only test a race if both read the state
    // from before either press was applied, so the other page's frames are
    // held until both presses are sent.
    otherFrames.hold();
    const sentBefore = ownerSent.length + otherSent.length;
    await Promise.all([pressPlayPause(page), pressPlayPause(otherPage)]);
    await expect
        .poll(() => ownerSent.length + otherSent.length - sentBefore)
        .toBeGreaterThanOrEqual(2);
    otherFrames.release();
}

async function expectBothPaused(page: Page, otherPage: Page, paused: boolean): Promise<void> {
    await expectPausedState(page, paused);
    await expectPausedState(otherPage, paused);
}

async function expectPlayheadHolds(page: Page, otherPage: Page): Promise<void> {
    // The playhead holds still once paused, and both pages agree on it.
    const pausedAt = (await mediaState(page))?.currentTime ?? 0;
    await page.waitForTimeout(800);
    const stillAt = (await mediaState(page))?.currentTime ?? 0;
    expect(Math.abs(stillAt - pausedAt)).toBeLessThan(0.1);
    const viewerAt = (await mediaState(otherPage))?.currentTime ?? 0;
    expect(Math.abs(viewerAt - stillAt)).toBeLessThan(0.5);
}

async function expectPauseLoggedOnce(page: Page): Promise<void> {
    // The owner's log: exactly one pause entry for the one real transition.
    await expect
        .poll(() => logRows(page, 'playback:pause'), { timeout: TIMEOUTS.ui })
        .toBeGreaterThanOrEqual(1);
    await page.waitForTimeout(500);
    expect(await logRows(page, 'playback:pause')).toBe(1);
}

function expectNoEcho(ownerSent: string[], otherSent: string[]): void {
    // No client re-sent a command in reaction to the remote apply.
    expect(ownerSent.length).toBeLessThanOrEqual(2);
    expect(otherSent.length).toBeLessThanOrEqual(1);
}

async function expectUnpauseLogged(page: Page): Promise<void> {
    await expect
        .poll(() => logRows(page, 'playback:unpause'), { timeout: TIMEOUTS.ui })
        .toBeGreaterThanOrEqual(2);
    await page.waitForTimeout(500);
    expect(await logRows(page, 'playback:unpause')).toBe(2);
    expect(await logRows(page, 'playback:pause')).toBe(1);
}

async function startSlowPlayback(page: Page, otherPage: Page) {
    await expectMedia(page);
    await expectMedia(otherPage);
    const cdp = await otherPage.context().newCDPSession(otherPage);
    await cdp.send('Emulation.setCPUThrottlingRate', { rate: 4 });
    await togglePlayback(page);
    await expectPausedState(otherPage, false);
    return cdp;
}

async function openSlowRace(page: Page, browser: Browser) {
    const ownerSent = trackSentPlayback(page);
    const roomId = await openOwnerRoom(page);
    const other = await browser.newContext();
    const otherPage = await other.newPage();
    const slowSent = trackSentPlayback(otherPage);
    await joinRoom(otherPage, roomId);
    await promoteToCohost(page, otherPage);
    const cdp = await startSlowPlayback(page, otherPage);
    return { cdp, other, otherPage, ownerSent, slowSent };
}

async function toggleEntries(page: Page): Promise<number> {
    const pauses = await logRows(page, 'playback:pause');
    const unpauses = await logRows(page, 'playback:unpause');
    return pauses + unpauses;
}

async function expectConverged(page: Page, otherPage: Page): Promise<void> {
    await expect
        .poll(
            async () => {
                const owner = (await mediaState(page))?.paused ?? null;
                const slow = (await mediaState(otherPage))?.paused ?? null;
                return owner !== null && owner === slow;
            },
            { timeout: TIMEOUTS.playback },
        )
        .toBe(true);
    await page.waitForTimeout(1500);
}

interface LogBounds {
    logBefore: number;
    ownerSent: string[];
    page: Page;
    sentBefore: number;
    slowSent: string[];
}

async function expectLogAtMostCommands({
    logBefore,
    ownerSent,
    page,
    sentBefore,
    slowSent,
}: LogBounds): Promise<void> {
    const sent = ownerSent.length + slowSent.length - sentBefore;
    const added = (await toggleEntries(page)) - logBefore;
    expect(added).toBeLessThanOrEqual(sent);
    expect(added).toBeGreaterThanOrEqual(1);
}

test('two co-hosts pressing play/pause together settle with one entry per transition', async ({
    page,
    browser,
}) => {
    const { other, otherFrames, otherPage, otherSent, ownerSent } = await openRace(page, browser);

    // Race 1: both press pause together.
    await pressTogether({ otherFrames, otherPage, otherSent, ownerSent, page });
    await expectBothPaused(page, otherPage, true);
    await expectPlayheadHolds(page, otherPage);
    await expectPauseLoggedOnce(page);
    expectNoEcho(ownerSent, otherSent);

    // Race 2: both press play together, again with the other page's frames held.
    await pressTogether({ otherFrames, otherPage, otherSent, ownerSent, page });
    await expectBothPaused(page, otherPage, false);
    await expectUnpauseLogged(page);

    await other.close();
});

test('a CPU-throttled viewer converges with the room after a race', async ({ page, browser }) => {
    // A slow tab toggles from a view that lags the room, so its command can
    // land as the opposite one. Which command wins is last-write-wins; what
    // must hold is that the room and both viewers end on the same state, and
    // that the log adds at most one entry per command sent.
    const { cdp, other, otherPage, ownerSent, slowSent } = await openSlowRace(page, browser);

    const sentBefore = ownerSent.length + slowSent.length;
    // The start of playback must be in the owner's log before the baseline is read;
    // otherwise that row arrives later and counts as a race entry.
    await expect
        .poll(() => logRows(page, 'playback:unpause'), { timeout: TIMEOUTS.ui })
        .toBeGreaterThanOrEqual(1);
    const logBefore = await toggleEntries(page);

    // One race: both press at once, then the room must settle with both
    // viewers agreeing and the log growing no faster than commands sent.
    await Promise.all([togglePlayback(page), togglePlayback(otherPage)]);
    await expectConverged(page, otherPage);
    await expectLogAtMostCommands({ logBefore, ownerSent, page, sentBefore, slowSent });

    await cdp.detach();
    await other.close();
});

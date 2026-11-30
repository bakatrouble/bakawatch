// Two co-hosts press the same play/pause button at nearly the same moment.
// The room must settle on one state, write one action-log entry per real
// transition, and no client may re-send a command in reaction to a remote
// apply (the echo guard).
import { expect, type Page, test, type WebSocketRoute } from '@playwright/test';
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
async function holdRoomFrames(page: Page) {
    let held = false;
    const pending: Array<() => void> = [];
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
        sent,
        hold() {
            held = true;
        },
        release() {
            held = false;
            for (const send of pending.splice(0)) {
                send();
            }
        },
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

test('two co-hosts pressing play/pause together settle with one entry per transition', async ({
    page,
    browser,
}) => {
    // Listen before the room opens its socket: the listener only sees sockets
    // created after it is attached.
    const ownerSent = trackSentPlayback(page);
    const roomId = await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);

    // A second member, promoted to co-host so both can toggle playback.
    const other = await browser.newContext();
    const otherPage = await other.newPage();
    const otherFrames = await holdRoomFrames(otherPage);
    const otherSent = otherFrames.sent;
    await joinRoom(otherPage, roomId);
    const otherName = await ownName(otherPage);
    await actionsFor(page, otherName).click();
    await page.getByTestId('room-presence-role-cohost').click();
    await expect(otherPage.getByTestId('playlist-media-url-input')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await page.keyboard.press('Escape');

    // The owner's Logs tab stays open for the whole run.
    await page.getByTestId('room-sidebar-tab-logs').click();

    // Start playback from the owner; both elements follow.
    await expectMedia(page);
    await expectMedia(otherPage);
    await pressPlayPause(page);
    await expect
        .poll(async () => (await mediaState(otherPage))?.paused ?? true, {
            timeout: TIMEOUTS.playback,
        })
        .toBe(false);

    // Race 1: both press pause together. The other page's room frames are held
    // until both presses are sent, so both presses read the playing state.
    otherFrames.hold();
    const sentBeforePause = ownerSent.length + otherSent.length;
    await Promise.all([pressPlayPause(page), pressPlayPause(otherPage)]);
    await expect
        .poll(() => ownerSent.length + otherSent.length - sentBeforePause)
        .toBeGreaterThanOrEqual(2);
    otherFrames.release();
    await expect
        .poll(async () => (await mediaState(page))?.paused ?? false, {
            timeout: TIMEOUTS.playback,
        })
        .toBe(true);
    await expect
        .poll(async () => (await mediaState(otherPage))?.paused ?? false, {
            timeout: TIMEOUTS.playback,
        })
        .toBe(true);

    // The playhead holds still once paused, and both pages agree on it.
    const pausedAt = (await mediaState(page))?.currentTime ?? 0;
    await page.waitForTimeout(800);
    const stillAt = (await mediaState(page))?.currentTime ?? 0;
    expect(Math.abs(stillAt - pausedAt)).toBeLessThan(0.1);
    const viewerAt = (await mediaState(otherPage))?.currentTime ?? 0;
    expect(Math.abs(viewerAt - stillAt)).toBeLessThan(0.5);

    // The owner's log: exactly one pause entry for the one real transition.
    await expect
        .poll(() => logRows(page, 'playback:pause'), { timeout: TIMEOUTS.ui })
        .toBeGreaterThanOrEqual(1);
    await page.waitForTimeout(500);
    expect(await logRows(page, 'playback:pause')).toBe(1);

    // No client re-sent a command in reaction to the remote apply.
    expect(ownerSent.length).toBeLessThanOrEqual(2);
    expect(otherSent.length).toBeLessThanOrEqual(1);

    // Race 2: both press play together, again with the other page's frames held.
    otherFrames.hold();
    const sentBeforePlay = ownerSent.length + otherSent.length;
    await Promise.all([pressPlayPause(page), pressPlayPause(otherPage)]);
    await expect
        .poll(() => ownerSent.length + otherSent.length - sentBeforePlay)
        .toBeGreaterThanOrEqual(2);
    otherFrames.release();
    await expect
        .poll(async () => (await mediaState(page))?.paused ?? true, {
            timeout: TIMEOUTS.playback,
        })
        .toBe(false);
    await expect
        .poll(async () => (await mediaState(otherPage))?.paused ?? true, {
            timeout: TIMEOUTS.playback,
        })
        .toBe(false);
    await expect
        .poll(() => logRows(page, 'playback:unpause'), { timeout: TIMEOUTS.ui })
        .toBeGreaterThanOrEqual(2);
    await page.waitForTimeout(500);
    expect(await logRows(page, 'playback:unpause')).toBe(2);
    expect(await logRows(page, 'playback:pause')).toBe(1);

    await other.close();
});

test('a CPU-throttled viewer converges with the room after a race', async ({ page, browser }) => {
    // A slow tab toggles from a view that lags the room, so its command can
    // land as the opposite one. Which command wins is last-write-wins; what
    // must hold is that the room and both viewers end on the same state, and
    // that the log adds at most one entry per command sent.
    const ownerSent = trackSentPlayback(page);
    const roomId = await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);

    const other = await browser.newContext();
    const otherPage = await other.newPage();
    const slowSent = trackSentPlayback(otherPage);
    await joinRoom(otherPage, roomId);
    const otherName = await ownName(otherPage);
    await actionsFor(page, otherName).click();
    await page.getByTestId('room-presence-role-cohost').click();
    await expect(otherPage.getByTestId('playlist-media-url-input')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await page.keyboard.press('Escape');
    await page.getByTestId('room-sidebar-tab-logs').click();

    await expectMedia(page);
    await expectMedia(otherPage);
    const cdp = await otherPage.context().newCDPSession(otherPage);
    await cdp.send('Emulation.setCPUThrottlingRate', { rate: 4 });

    await togglePlayback(page);
    await expect
        .poll(async () => (await mediaState(otherPage))?.paused ?? true, {
            timeout: TIMEOUTS.playback,
        })
        .toBe(false);

    const entriesBefore = async () =>
        (await logRows(page, 'playback:pause')) + (await logRows(page, 'playback:unpause'));
    const sentBefore = ownerSent.length + slowSent.length;
    // The start of playback must be in the owner's log before the baseline is read;
    // otherwise that row arrives later and counts as a race entry.
    await expect
        .poll(() => logRows(page, 'playback:unpause'), { timeout: TIMEOUTS.ui })
        .toBeGreaterThanOrEqual(1);
    const logBefore = await entriesBefore();

    // One race: both press at once, then the room must settle with both
    // viewers agreeing and the log growing no faster than commands sent.
    await Promise.all([togglePlayback(page), togglePlayback(otherPage)]);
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

    const sent = ownerSent.length + slowSent.length - sentBefore;
    const added = (await entriesBefore()) - logBefore;
    expect(added).toBeLessThanOrEqual(sent);
    expect(added).toBeGreaterThanOrEqual(1);

    await cdp.detach();
    await other.close();
});

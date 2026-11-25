// Two moderators press the same play/pause button at nearly the same moment.
// The room must settle on one state, write one action-log entry per real
// transition, and no client may re-send a command in reaction to a remote
// apply (the echo guard).
import { expect, type Page, test } from '@playwright/test';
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

// The viewer strip of one page (the room sidebar's "Viewers" region).
function viewers(page: Page) {
    return page.getByRole('region', { name: 'Viewers' });
}

// The display name this page's own row shows (the row with the "You" dot).
async function ownName(page: Page): Promise<string> {
    const name = viewers(page).locator(
        '.room-presence-user:has([aria-label="You"]) .room-presence-name',
    );
    await expect(name).toHaveCount(1, { timeout: TIMEOUTS.ui });
    return ((await name.textContent()) ?? '').trim();
}

function actionsFor(page: Page, name: string) {
    return viewers(page).getByRole('button', { name: `Actions for ${name}`, exact: true });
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
async function logRows(page: Page, prefix: string): Promise<number> {
    const log = page.getByLabel('action log', { exact: true });
    return log.getByText(new RegExp(`^${prefix}`)).count();
}

test('two moderators pressing play/pause together settle with one entry per transition', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);
    const ownerSent = trackSentPlayback(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);

    // A second member, promoted to moderator so both can toggle playback.
    const other = await browser.newContext();
    const otherPage = await other.newPage();
    const otherSent = trackSentPlayback(otherPage);
    await joinRoom(otherPage, roomId);
    const otherName = await ownName(otherPage);
    await actionsFor(page, otherName).click();
    await page.getByRole('menuitemcheckbox', { name: 'Moderator', exact: true }).click();
    await expect(otherPage.getByRole('textbox', { name: 'media url', exact: true })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await page.keyboard.press('Escape');

    // The owner's Logs tab stays open for the whole run.
    await page.getByRole('button', { name: 'Logs' }).click();

    // Start playback from the owner; both elements follow.
    await expectMedia(page);
    await expectMedia(otherPage);
    await togglePlayback(page);
    await expect
        .poll(async () => (await mediaState(otherPage))?.paused ?? true, {
            timeout: TIMEOUTS.playback,
        })
        .toBe(false);

    // Race 1: both press pause together.
    await Promise.all([togglePlayback(page), togglePlayback(otherPage)]);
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
        .poll(() => logRows(page, 'Paused at'), { timeout: TIMEOUTS.ui })
        .toBeGreaterThanOrEqual(1);
    await page.waitForTimeout(500);
    expect(await logRows(page, 'Paused at')).toBe(1);

    // No client re-sent a command in reaction to the remote apply.
    expect(ownerSent.length).toBeLessThanOrEqual(2);
    expect(otherSent.length).toBeLessThanOrEqual(1);

    // Race 2: both press play together.
    await Promise.all([togglePlayback(page), togglePlayback(otherPage)]);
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
        .poll(() => logRows(page, 'Playing from'), { timeout: TIMEOUTS.ui })
        .toBeGreaterThanOrEqual(2);
    await page.waitForTimeout(500);
    expect(await logRows(page, 'Playing from')).toBe(2);
    expect(await logRows(page, 'Paused at')).toBe(1);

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
    await page.getByRole('menuitemcheckbox', { name: 'Moderator', exact: true }).click();
    await expect(otherPage.getByRole('textbox', { name: 'media url', exact: true })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await page.keyboard.press('Escape');
    await page.getByRole('button', { name: 'Logs' }).click();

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
        (await logRows(page, 'Paused at')) + (await logRows(page, 'Playing from'));
    const sentBefore = ownerSent.length + slowSent.length;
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

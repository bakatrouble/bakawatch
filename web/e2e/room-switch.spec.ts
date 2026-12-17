import { type Browser, type BrowserContext, type Page, expect, test } from '@playwright/test';

import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectReady,
    expectViewerCount,
    joinRoom,
    playlistRows,
    registerViaApi,
} from './support/helpers';

interface SwitchFrame {
    room: string;
    panel: string;
    total: string;
    viewers: string;
}

// Records what the room page draws from now on: one frame per DOM mutation,
// with the room header title, the playlist panel, and the viewers strip.
const RECORDER = `
    window.roomSwitchFrames = [];
    const snap = () => ({
        room: document.querySelector('[data-testid="room-header-title"]')?.textContent ?? '',
        panel: document.querySelector('[data-testid="playlist-panel"]')?.textContent ?? '',
        total:
            document
                .querySelector('[data-testid="room-presence-total"]')
                ?.getAttribute('aria-label') ?? '',
        viewers: document.querySelector('[data-testid="room-viewers"]')?.textContent ?? '',
    });
    const observer = new MutationObserver(() => window.roomSwitchFrames.push(snap()));
    observer.observe(document.body, { characterData: true, childList: true, subtree: true });
    window.roomSwitchFrames.push(snap());
`;

// Room B: one item (wide), the owner alone. Room A: another item (short) and a
// second viewer. The page ends on A, the owner's account is logged in.
async function setUpTwoRooms(
    page: Page,
    browser: Browser,
): Promise<{ roomA: string; roomB: string; viewer: BrowserContext }> {
    await registerViaApi(page.context());
    const roomB = await createRandomRoom(page);
    await addMedia(page, MEDIA.wide);
    await expectReady(page, 0);

    const roomA = await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);
    const viewer = await browser.newContext();
    await joinRoom(await viewer.newPage(), roomA);
    await expectViewerCount(page, 2);
    return { roomA, roomB, viewer };
}

// The room switch the way a person makes it: My rooms, then the room's link.
// The room page stays mounted; only its route id changes.
async function switchToOwnedRoom(page: Page, target: string): Promise<void> {
    await page.getByTestId('account-menu-trigger').click();
    await page.getByTestId('account-menu-my-rooms').click();
    await page.getByTestId('my-rooms-dialog').getByTestId(`my-room-link-${target}`).click();
    await expect(page).toHaveURL(new RegExp(`/room/${target}$`), { timeout: TIMEOUTS.ui });
}

test('switching rooms shows the new room playlist and viewers', async ({ page, browser }) => {
    const { roomB, viewer } = await setUpTwoRooms(page, browser);
    await switchToOwnedRoom(page, roomB);

    // The new room's own item, and the owner as the only viewer.
    await expect(playlistRows(page)).toHaveCount(1, { timeout: TIMEOUTS.ui });
    // oxlint-disable-next-line e2e/no-content-assertions -- item name from the fixture URL
    await expect(page.getByTestId('playlist-panel')).toContainText('wide', {
        timeout: TIMEOUTS.ui,
    });
    await expectViewerCount(page, 1);
    await expect(page.getByTestId('room-viewers').getByTestId('room-presence-row')).toHaveCount(1);

    await viewer.close();
});

test('no frame drawn for the new room shows the room being left', async ({ page, browser }) => {
    const { roomA, roomB, viewer } = await setUpTwoRooms(page, browser);
    // The header title is the room the page is on; it is drawn in the same
    // render as the panels, so frames before it still show the old room.
    // oxlint-disable-next-line e2e/no-content-assertions -- the room slug this test created
    await expect(page.getByTestId('room-header-title')).toHaveText(roomA);
    await page.evaluate(RECORDER);
    await switchToOwnedRoom(page, roomB);
    await expectViewerCount(page, 1);

    const frames = await page.evaluate(
        () => (window as unknown as { roomSwitchFrames: SwitchFrame[] }).roomSwitchFrames,
    );
    const onB = frames.filter((frame) => frame.room === roomB);
    expect(onB.length).toBeGreaterThan(1);
    expect(onB.filter((frame) => frame.panel.includes('short'))).toEqual([]);
    expect(onB.filter((frame) => frame.total === '2 viewers')).toEqual([]);
    // No empty placeholder shows while B's snapshot and presence are on their way.
    expect(onB.filter((frame) => frame.panel.includes('No items yet'))).toEqual([]);
    expect(onB.filter((frame) => frame.viewers.includes('No viewers yet'))).toEqual([]);

    await viewer.close();
});

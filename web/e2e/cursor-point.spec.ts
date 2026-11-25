// Shared pointer (`cursor:point`, SYNC-270): holding the activation over the
// picture shows a named marker to every other viewer at the same relative
// spot; release removes it. The activation and the sharing switch are device
// preferences in Settings and persist. Checks read the DOM and the frames
// sent over the socket, never pixels.
import { type Browser, expect, type Page, test, type WebSocket } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, expectMedia, expectReady, joinRoom } from './support/helpers';

const PREFS_ACTIVATION_KEY = 'bakawatch.pointerActivation';
const PREFS_SHARING_KEY = 'bakawatch.pointerSharing';

function settingsDialog(page: Page) {
    return page.getByRole('dialog', { name: 'Settings', exact: true });
}

// The shared-pointer group only: "Off" also names the ambient-light choice.
async function choosePref(page: Page, label: string): Promise<void> {
    await page.getByRole('button', { name: 'Preferences', exact: true }).click();
    const dialog = settingsDialog(page);
    await expect(dialog).toBeVisible({ timeout: TIMEOUTS.ui });
    const group = dialog.getByRole('group', { name: 'Shared pointer' });
    await group.getByRole('button', { name: label, exact: true }).click();
    await expect(group.getByRole('button', { name: label, exact: true })).toHaveAttribute(
        'aria-pressed',
        'true',
    );
    await dialog.getByRole('button', { name: 'Done', exact: true }).click();
    await expect(dialog).toBeHidden();
}

/** Every `cursor:point` frame this page sends, in order. */
function trackPointFrames(page: Page): string[] {
    const frames: string[] = [];
    page.on('websocket', (socket: WebSocket) => {
        socket.on('framesent', (event) => {
            const text = typeof event.payload === 'string' ? event.payload : '';
            if (text.includes('"cursor:point"')) {
                frames.push(text);
            }
        });
    });
    return frames;
}

/** Centre of the room's picture box, in page coordinates. */
async function boxCentre(page: Page): Promise<{ x: number; y: number }> {
    const box = await page.locator('.room-player-box').boundingBox();
    expect(box).not.toBeNull();
    return { x: (box?.x ?? 0) + (box?.width ?? 0) / 2, y: (box?.y ?? 0) + (box?.height ?? 0) / 2 };
}

/** Marker elements other viewers render, with their left/top style in px. */
function remoteMarkers(page: Page) {
    return page.locator('.room-player-box .pointer-layer > .pointer-marker');
}

async function markerPosition(page: Page): Promise<{ left: number; top: number }> {
    return page
        .locator('.room-player-box .pointer-layer > .pointer-marker')
        .first()
        .evaluate((el) => ({
            left: Number.parseFloat((el as HTMLElement).style.left),
            top: Number.parseFloat((el as HTMLElement).style.top),
        }));
}

async function setupRoomWithViewer(page: Page, browser: Browser) {
    const roomId = await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    await expectMedia(page);

    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);
    await expectMedia(viewerPage);
    return { viewer, viewerPage };
}

test('a held right button shows the named marker to another viewer, and release removes it', async ({
    page,
    browser,
}) => {
    const { viewer, viewerPage } = await setupRoomWithViewer(page, browser);

    const center = await boxCentre(page);
    await page.mouse.move(center.x, center.y);
    await page.mouse.down({ button: 'right' });

    // The holder sees its own marker and the hidden native cursor.
    await expect(page.locator('.pointer-dot-local')).toHaveCount(1);
    await expect(page.locator('.room-player-box.cursor-hidden')).toHaveCount(1);

    // The other viewer shows one named marker at the same relative spot: the
    // centre of its own picture box (the picture is centred in both layouts).
    const marker = remoteMarkers(viewerPage);
    await expect(marker).toHaveCount(1, { timeout: TIMEOUTS.ui });
    await expect(marker.locator('.pointer-name')).not.toHaveText('');
    const viewerBox = await viewerPage.locator('.room-player-box').boundingBox();
    const position = await markerPosition(viewerPage);
    expect(Math.abs(position.left - (viewerBox?.width ?? 0) / 2)).toBeLessThan(2);
    expect(Math.abs(position.top - (viewerBox?.height ?? 0) / 2)).toBeLessThan(2);

    await page.mouse.up({ button: 'right' });
    await expect(page.locator('.pointer-dot-local')).toHaveCount(0);
    await expect(remoteMarkers(viewerPage)).toHaveCount(0, { timeout: TIMEOUTS.ui });
    await viewer.close();
});

test('the activation preference changes which button shares, and it persists', async ({
    page,
    browser,
}) => {
    const { viewer, viewerPage } = await setupRoomWithViewer(page, browser);
    await choosePref(page, 'Middle button');
    expect(await page.evaluate((key) => localStorage.getItem(key), PREFS_ACTIVATION_KEY)).toBe(
        'middle',
    );

    const center = await boxCentre(page);
    await page.mouse.move(center.x, center.y);
    // The right button no longer shares.
    await page.mouse.down({ button: 'right' });
    await expect(page.locator('.pointer-dot-local')).toHaveCount(0);
    await page.mouse.up({ button: 'right' });

    await page.mouse.down({ button: 'middle' });
    await expect(page.locator('.pointer-dot-local')).toHaveCount(1);
    await expect(remoteMarkers(viewerPage)).toHaveCount(1, { timeout: TIMEOUTS.ui });
    await page.mouse.up({ button: 'middle' });
    await expect(remoteMarkers(viewerPage)).toHaveCount(0, { timeout: TIMEOUTS.ui });

    // Across a reload the stored choice still applies.
    await page.reload();
    await expect(page.locator('.room-stage')).toBeVisible({ timeout: TIMEOUTS.ui });
    await page.mouse.move(center.x, center.y);
    await page.mouse.down({ button: 'right' });
    await expect(page.locator('.pointer-dot-local')).toHaveCount(0);
    await page.mouse.up({ button: 'right' });
    await viewer.close();
});

test('with sharing off nothing is sent, and turning it back on sends again', async ({
    page,
    browser,
}) => {
    // Listen before the room socket opens: page-level websocket events only
    // cover sockets created after the listener is attached.
    const frames = trackPointFrames(page);
    const { viewer } = await setupRoomWithViewer(page, browser);

    await choosePref(page, 'Do not share');
    expect(await page.evaluate((key) => localStorage.getItem(key), PREFS_SHARING_KEY)).toBe('off');

    const center = await boxCentre(page);
    await page.mouse.move(center.x, center.y);
    await page.mouse.down({ button: 'right' });
    await page.mouse.move(center.x + 10, center.y + 10);
    await page.mouse.up({ button: 'right' });
    expect(frames).toEqual([]);

    await choosePref(page, 'Share');
    await page.mouse.move(center.x, center.y);
    await page.mouse.down({ button: 'right' });
    await page.mouse.up({ button: 'right' });
    await expect.poll(() => frames.length, { timeout: TIMEOUTS.ui }).toBeGreaterThan(0);
    // Every active frame is followed by a clear, so the last one clears the marker.
    await expect
        .poll(() => frames.at(-1) ?? '', { timeout: TIMEOUTS.ui })
        .toContain('"active":false');
    await viewer.close();
});

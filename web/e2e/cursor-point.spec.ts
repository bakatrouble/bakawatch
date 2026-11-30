// Shared pointer (`cursor:point`): holding the activation over the
// picture shows a named marker to every other viewer; release removes it. The activation and the sharing switch are device
// preferences in Settings and persist. Checks read the DOM and the frames
// sent over the socket, never pixels.
import { type Browser, expect, type Page, test, type WebSocket } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, expectMedia, expectReady, joinRoom } from './support/helpers';

const PREFS_ACTIVATION_KEY = 'bakawatch.pointerActivation';
const PREFS_SHARING_KEY = 'bakawatch.pointerSharing';

function settingsDialog(page: Page) {
    return page.getByTestId('settings-dialog');
}

// The shared-pointer group only: "Off" also names the ambient-light choice.
// The shared pointer's enabled checkbox, inside the Settings dialog.
async function setSharing(page: Page, enabled: boolean): Promise<void> {
    await page.getByTestId('account-preferences').click();
    const dialog = settingsDialog(page);
    await expect(dialog).toBeVisible({ timeout: TIMEOUTS.ui });
    const box = dialog
        .getByTestId('settings-shared-pointer-group')
        .getByTestId('settings-shared-pointer-enabled');
    await box.getByRole('checkbox').setChecked(enabled);
    await dialog.getByTestId('settings-done').click();
    await expect(dialog).toBeHidden();
}

async function choosePref(page: Page, value: 'right' | 'middle' | 'key'): Promise<void> {
    await page.getByTestId('account-preferences').click();
    const dialog = settingsDialog(page);
    await expect(dialog).toBeVisible({ timeout: TIMEOUTS.ui });
    await page.getByTestId('settings-pointer-button').click();
    await page.getByTestId(`settings-pointer-option-${value}`).click();
    await dialog.getByTestId('settings-done').click();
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

/** Marker elements other viewers render. */
function remoteMarkers(page: Page) {
    return page.locator('.room-player-box .pointer-layer > .pointer-marker');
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

    // The other viewer shows one named marker.
    const marker = remoteMarkers(viewerPage);
    await expect(marker).toHaveCount(1, { timeout: TIMEOUTS.ui });
    await expect(marker.locator('.pointer-name')).not.toHaveText('');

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
    await choosePref(page, 'middle');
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

    await setSharing(page, false);
    expect(await page.evaluate((key) => localStorage.getItem(key), PREFS_SHARING_KEY)).toBe('off');

    const center = await boxCentre(page);
    await page.mouse.move(center.x, center.y);
    await page.mouse.down({ button: 'right' });
    await page.mouse.move(center.x + 10, center.y + 10);
    await page.mouse.up({ button: 'right' });
    expect(frames).toEqual([]);

    await setSharing(page, true);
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

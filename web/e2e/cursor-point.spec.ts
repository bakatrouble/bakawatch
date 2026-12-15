// Shared pointer (`cursor:point`): holding the activation over the
// picture shows a named marker to every other viewer; release removes it. The activation and the sharing switch are device
// preferences in Settings and persist. Checks read the DOM and the frames
// sent over the socket, never pixels.
import { type Browser, type Page, type WebSocket, expect, test } from '@playwright/test';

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

async function expectLocalMarker(page: Page, count: number): Promise<void> {
    await expect(page.locator('.pointer-dot-local')).toHaveCount(count);
}

async function expectNamedMarker(page: Page): Promise<void> {
    const marker = remoteMarkers(page);
    await expect(marker).toHaveCount(1, { timeout: TIMEOUTS.ui });
    await expect(marker.locator('.pointer-name')).not.toHaveText('');
}

async function expectNoRemoteMarker(page: Page): Promise<void> {
    await expect(remoteMarkers(page)).toHaveCount(0, { timeout: TIMEOUTS.ui });
}

async function moveToCentre(page: Page): Promise<void> {
    const center = await boxCentre(page);
    await page.mouse.move(center.x, center.y);
}

async function expectStoredPref(page: Page, key: string, value: string): Promise<void> {
    expect(await page.evaluate((storageKey) => localStorage.getItem(storageKey), key)).toBe(value);
}

async function expectRightButtonIgnored(page: Page): Promise<void> {
    // The right button does not share.
    await page.mouse.down({ button: 'right' });
    await expect(page.locator('.pointer-dot-local')).toHaveCount(0);
    await page.mouse.up({ button: 'right' });
}

async function expectMiddleButtonShares(page: Page, viewerPage: Page): Promise<void> {
    await page.mouse.down({ button: 'middle' });
    await expect(page.locator('.pointer-dot-local')).toHaveCount(1);
    await expect(remoteMarkers(viewerPage)).toHaveCount(1, { timeout: TIMEOUTS.ui });
    await page.mouse.up({ button: 'middle' });
    await expectNoRemoteMarker(viewerPage);
}

async function reloadWithStage(page: Page): Promise<void> {
    await page.reload();
    await expect(page.locator('.room-stage')).toBeVisible({ timeout: TIMEOUTS.ui });
}

async function expectSharingOffSendsNothing(page: Page, frames: string[]): Promise<void> {
    await setSharing(page, false);
    await expectStoredPref(page, PREFS_SHARING_KEY, 'off');

    const center = await boxCentre(page);
    await page.mouse.move(center.x, center.y);
    await page.mouse.down({ button: 'right' });
    await page.mouse.move(center.x + 10, center.y + 10);
    await page.mouse.up({ button: 'right' });
    expect(frames).toEqual([]);
}

async function expectSharingOnSendsAgain(page: Page, frames: string[]): Promise<void> {
    await setSharing(page, true);
    await moveToCentre(page);
    await page.mouse.down({ button: 'right' });
    await page.mouse.up({ button: 'right' });
    await expect.poll(() => frames.length, { timeout: TIMEOUTS.ui }).toBeGreaterThan(0);
    // Every active frame is followed by a clear, so the last one clears the marker.
    await expect
        .poll(() => frames.at(-1) ?? '', { timeout: TIMEOUTS.ui })
        .toContain('"active":false');
}

async function setupRoomWithViewer(page: Page, browser: Browser, media: string = MEDIA.long) {
    const roomId = await createRandomRoom(page);
    await addMedia(page, media);
    await expectReady(page, 0);
    await expectMedia(page);

    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);
    await expectMedia(viewerPage);
    return { viewer, viewerPage };
}

/** Centre of the first element matching `selector`, or null when absent. */
// Where the dot sits is the behaviour under test, so the layout is read.
async function dotCentre(page: Page, selector: string): Promise<{ x: number; y: number } | null> {
    return page.evaluate((sel) => {
        const el = document.querySelector(sel);
        if (el === null) {
            return null;
        }
        // eslint-disable-next-line no-restricted-properties -- where the dot sits is what is tested
        const rect = el.getBoundingClientRect();
        return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
    }, selector);
}

/**
 * Page coordinates of the picture fraction (`fx`, `fy`) on this page: the
 * letterboxed picture inside the media element (piercing the hlsjs-video
 * shadow root), computed from the element box and its intrinsic size.
 */
async function picturePoint(page: Page, fx: number, fy: number): Promise<{ x: number; y: number }> {
    return page.evaluate(
        ([fractionX, fractionY]) => {
            const host = document.querySelector(
                '.room-player-box video, .room-player-box hlsjs-video',
            );
            const video =
                host instanceof HTMLVideoElement
                    ? host
                    : (host?.shadowRoot?.querySelector('video') ?? null);
            if (video === null || video.videoWidth <= 0) {
                throw new Error('no media element with a picture');
            }
            // eslint-disable-next-line no-restricted-properties -- where the dot sits is what is tested
            const box = video.getBoundingClientRect();
            const scale = Math.min(box.width / video.videoWidth, box.height / video.videoHeight);
            const width = video.videoWidth * scale;
            const height = video.videoHeight * scale;
            return {
                x: box.left + (box.width - width) / 2 + fractionX * width,
                y: box.top + (box.height - height) / 2 + fractionY * height,
            };
        },
        [fx, fy] as const,
    );
}

/** The dot for `selector` settles within 2 px of `target` (page coordinates). */
async function expectDotNear(
    page: Page,
    selector: string,
    target: { x: number; y: number },
): Promise<void> {
    await expect
        .poll(
            async () => {
                const centre = await dotCentre(page, selector);
                return (
                    centre !== null &&
                    Math.abs(centre.x - target.x) <= 2 &&
                    Math.abs(centre.y - target.y) <= 2
                );
            },
            { timeout: TIMEOUTS.ui },
        )
        .toBe(true);
}

/** Move the held pointer to a picture fraction and check both dots sit on it. */
async function probeAt(page: Page, viewerPage: Page, fx: number): Promise<void> {
    const target = await picturePoint(page, fx, 0.5);
    await page.mouse.move(target.x, target.y);
    await expectDotNear(page, '.pointer-dot-local', target);
    await expectDotNear(
        viewerPage,
        '.pointer-marker .pointer-dot',
        await picturePoint(viewerPage, fx, 0.5),
    );
}

/** Fullscreen the skin root, as its own fullscreen button does (needs a click first). */
async function enterSkinFullscreen(page: Page): Promise<void> {
    await page.locator('.room-layout').click({ position: { x: 1, y: 1 } });
    const changed = page.evaluate(
        () =>
            new Promise<void>((resolve) =>
                document.addEventListener('fullscreenchange', () => resolve(), { once: true }),
            ),
    );
    await page.evaluate(() =>
        document.querySelector<HTMLElement>('.video-skin-root')?.requestFullscreen(),
    );
    await changed;
    // The pointer layer moves inside the fullscreen element, the only thing shown.
    await expect
        .poll(
            () =>
                page.evaluate(
                    () =>
                        document.fullscreenElement?.contains(
                            document.querySelector('.pointer-layer'),
                        ) ?? false,
                ),
            { timeout: TIMEOUTS.ui },
        )
        .toBe(true);
}

test('a held right button shows the named marker to another viewer, and release removes it', async ({
    page,
    browser,
}) => {
    const { viewer, viewerPage } = await setupRoomWithViewer(page, browser);

    await moveToCentre(page);
    await page.mouse.down({ button: 'right' });

    // The holder sees its own marker and the hidden native cursor.
    await expectLocalMarker(page, 1);

    // The other viewer shows one named marker.
    await expectNamedMarker(viewerPage);

    await page.mouse.up({ button: 'right' });
    await expectLocalMarker(page, 0);
    await expectNoRemoteMarker(viewerPage);
    await viewer.close();
});

test('the activation preference changes which button shares, and it persists', async ({
    page,
    browser,
}) => {
    const { viewer, viewerPage } = await setupRoomWithViewer(page, browser);
    await choosePref(page, 'middle');
    await expectStoredPref(page, PREFS_ACTIVATION_KEY, 'middle');

    await moveToCentre(page);
    await expectRightButtonIgnored(page);
    await expectMiddleButtonShares(page, viewerPage);

    // Across a reload the stored choice still applies.
    await reloadWithStage(page);
    await moveToCentre(page);
    await expectRightButtonIgnored(page);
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

    await expectSharingOffSendsNothing(page, frames);
    await expectSharingOnSendsAgain(page, frames);
    await viewer.close();
});

/** Hold the pointer and probe two fractions, windowed and pillarboxed. */
async function probeWindowed(page: Page, viewerPage: Page): Promise<void> {
    const start = await picturePoint(page, 0.75, 0.5);
    await page.mouse.move(start.x, start.y);
    await page.mouse.down({ button: 'right' });
    await expectLocalMarker(page, 1);
    await probeAt(page, viewerPage, 0.75);
    await probeAt(page, viewerPage, 0.25);

    // A wider stage than the picture: the mapping must follow the picture rect.
    await page.setViewportSize({ height: 650, width: 1700 });
    await page.waitForTimeout(500);
    await probeAt(page, viewerPage, 0.75);
    await page.setViewportSize({ height: 720, width: 1280 });
    await page.waitForTimeout(500);
    await page.mouse.up({ button: 'right' });
    await expectLocalMarker(page, 0);
}

/** Hold the pointer and probe two fractions while the owner is fullscreen. */
async function probeFullscreen(page: Page, viewerPage: Page): Promise<void> {
    await enterSkinFullscreen(page);
    const start = await picturePoint(page, 0.75, 0.5);
    await page.mouse.move(start.x, start.y);
    await page.mouse.down({ button: 'right' });
    await probeAt(page, viewerPage, 0.75);
    await probeAt(page, viewerPage, 0.25);
    await page.mouse.up({ button: 'right' });
    await page.evaluate(() => document.exitFullscreen().catch(() => undefined));
}

test('the marker dot sits on the pointed spot, windowed, pillarboxed and fullscreen', async ({
    page,
    browser,
}) => {
    // The 21:9 clip letterboxes in the stage; an ultrawide viewport pillarboxes it.
    const { viewer, viewerPage } = await setupRoomWithViewer(page, browser, MEDIA.wide);
    await probeWindowed(page, viewerPage);
    await probeFullscreen(page, viewerPage);
    await viewer.close();
});

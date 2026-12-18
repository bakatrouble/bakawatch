// Shared page helpers for the web e2e suite. Every helper drives the app the
// way a person would (accessible names, real clicks) so the specs stay short.
import { type BrowserContext, type Page, expect } from '@playwright/test';

import { APP_URL, FIXTURE_URL, PASSWORD, TIMEOUTS } from './config';

let counter = 0;

/** A lowercase tag valid in usernames and room slugs. */
export function uniqueTag(prefix: string): string {
    counter += 1;
    const stamp = `${Date.now().toString(36)}${counter.toString(36)}`;
    const salt = Math.random().toString(36).slice(2, 7);
    return `${prefix}-${stamp}${salt}`.toLowerCase().replace(/[^a-z0-9-]/g, '-');
}

export interface Credentials {
    username: string;
    password: string;
}

/** Register through the real API; the session cookie lands in the context. */
export async function registerViaApi(
    context: BrowserContext,
    username = uniqueTag('user'),
    password = PASSWORD,
): Promise<Credentials> {
    const response = await context.request.post(`${APP_URL}/api/auth/register`, {
        data: { password, username },
    });
    if (response.status() !== 201) {
        throw new Error(
            `register ${username} failed: ${response.status()} ${await response.text()}`,
        );
    }
    return { password, username };
}

/** localStorage key of the device's mobile room layout (src/stores/device-prefs.ts). */
export const MOBILE_LAYOUT_KEY = 'bakawatch.mobileRoomLayout';

/** localStorage key of the device's ambient light setting (the same store). */
export const AMBIENT_LIGHT_KEY = 'bakawatch.ambientLight';

/**
 * Choose the mobile room layout for every page of this context. The init
 * script writes the key only when it is absent, so a reload keeps the value
 * the page stored (the toggle persists across reloads).
 */
export async function preferMobileLayout(
    context: BrowserContext,
    layout: 'sheet' | 'panel',
): Promise<void> {
    await context.addInitScript(
        ([key, value]) => {
            try {
                if (window.localStorage.getItem(key) === null) {
                    window.localStorage.setItem(key, value);
                }
            } catch {
                // Pages without storage access keep the default.
            }
        },
        [MOBILE_LAYOUT_KEY, layout] as const,
    );
}

/**
 * Open a fresh room from the landing page's random-room button and wait for
 * the room page, without assuming the sidebar is open (the mobile bottom sheet
 * starts closed).
 */
export async function enterRandomRoom(page: Page): Promise<string> {
    await page.goto('/');
    await page.getByTestId('landing-random-room').click();
    // The landing page creates the room over REST, then opens /room/<slug>.
    await expect
        .poll(() => /\/room\/(?<roomId>[^/?#]+)/.exec(page.url())?.groups?.roomId ?? '', {
            timeout: TIMEOUTS.ui,
        })
        .not.toBe('');
    await expect(page.locator('.room-layout')).toBeVisible({ timeout: TIMEOUTS.ui });
    return roomIdFromUrl(page);
}

/** Open a fresh room with the sidebar's add-media field in view. */
export async function createRandomRoom(page: Page): Promise<string> {
    const roomId = await enterRandomRoom(page);
    await expect(page.getByTestId('playlist-media-url-input')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    return roomId;
}

/** The slug in `/room/<slug>`. */
export function roomIdFromUrl(page: Page): string {
    const match = /\/room\/(?<roomId>[^/?#]+)/.exec(page.url());
    const roomId = match?.groups?.roomId;
    if (roomId === undefined) {
        throw new Error(`not on a room page: ${page.url()}`);
    }
    return roomId;
}

/** Join an existing room as whoever this context is. */
export async function joinRoom(page: Page, roomId: string): Promise<void> {
    await page.goto(`/room/${roomId}`);
    // The room stage: the room player's own container.
    await expect(page.getByTestId('room-player')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
}

/** The owner's control URL as the Embeds popover offers it. An anonymous
 *  owner's identity lives in the URL hash, so a bare /control URL is a guest. */
export async function ownerControlUrl(ownerPage: Page): Promise<string> {
    await ownerPage.getByTestId('sidebar-embeds').click();
    const href = await ownerPage.getByTestId('embeds-control-link').getAttribute('href');
    await ownerPage.keyboard.press('Escape');
    if (href === null) {
        throw new Error('the Embeds popover has no Control embed link');
    }
    return new URL(href, ownerPage.url()).href;
}

/** Queue one media URL through the playlist panel's add form. */
export async function addMedia(page: Page, url: string): Promise<void> {
    await page.getByTestId('playlist-media-url-input').fill(url);
    await page.getByTestId('playlist-add-media').click();
}

/**
 * Click the player's own click surface, which toggles play/pause like a person
 * clicking the video. `force` skips Playwright's hit test: the transparent
 * overlay above the video is exactly the element that receives the click, and
 * the layering check reports it as an interceptor.
 */
export async function togglePlayback(page: Page): Promise<void> {
    await page.locator('[data-click-layer]').first().click({ force: true });
}

/** The playlist rows, in order. */
export function playlistRows(page: Page) {
    return page.getByTestId('playlist-row');
}

/** Wait for the item at `index` to reach `ready` and return its row. */
export async function expectReady(page: Page, index = 0) {
    const row = playlistRows(page).nth(index);
    await expect(row).toBeVisible({ timeout: TIMEOUTS.resolve });
    // Every unresolved row reports its own status line (the panel has no
    // global notice any more); wait for the playlist to leave that state.
    const rowStatus = page.getByTestId('playlist-row').locator('.playlist-row-status');
    await expect(rowStatus).toHaveCount(0, { timeout: TIMEOUTS.resolve });
    await expect(row.locator('.playlist-row-status')).toHaveCount(0);
    return row;
}

/** Wait for the item at `index` to end in the error state. */
export async function expectErrorRow(page: Page, index = 0) {
    const row = playlistRows(page).nth(index);
    await expect(row).toBeVisible({ timeout: TIMEOUTS.resolve });
    await expect(row.getByTestId('playlist-row-retry')).toBeVisible({ timeout: TIMEOUTS.resolve });
    return row;
}

/** Total viewers shown by the presence panel. */
export async function expectViewerCount(page: Page, count: number): Promise<void> {
    await expect(
        page.getByTestId('room-viewers').getByTestId('room-presence-total'),
    ).toHaveAttribute('aria-label', `${count} viewers`, { timeout: TIMEOUTS.ui });
}

/** A `<video>` element inside the room player, or null when not mounted yet. */
export function mediaState(page: Page) {
    return page.evaluate(() => {
        // The HLS path renders the element inside the hlsjs-video shadow root.
        const findVideo = (root: Document | ShadowRoot | Element): HTMLVideoElement | null => {
            const direct = root.querySelector('video');
            if (direct) {
                return direct;
            }
            for (const element of root.querySelectorAll('*')) {
                if (element.shadowRoot) {
                    const found = findVideo(element.shadowRoot);
                    if (found) {
                        return found;
                    }
                }
            }
            return null;
        };
        const video = findVideo(document);
        if (!video) {
            return null;
        }
        return {
            currentTime: video.currentTime,
            ended: video.ended,
            paused: video.paused,
            readyState: video.readyState,
            src: video.currentSrc || video.src,
        };
    });
}

/**
 * Record every websocket frame the page sends (`>`) and receives (`<`) from
 * now on. Call it before the page opens the room socket.
 */
export function recordSocketFrames(page: Page): string[] {
    const frames: string[] = [];
    page.on('websocket', (socket) => {
        socket.on('framesent', (event) => frames.push(`>${String(event.payload)}`));
        socket.on('framereceived', (event) => frames.push(`<${String(event.payload)}`));
    });
    return frames;
}

/** Flip one fixture path between 200 and 404. */
export async function setFixtureStatus(path: string, status: 200 | 404): Promise<void> {
    const response = await fetch(`${FIXTURE_URL}/__control/status`, {
        body: JSON.stringify({ path, status }),
        headers: { 'content-type': 'application/json' },
        method: 'POST',
    });
    if (!response.ok) {
        throw new Error(`fixture control failed: ${response.status}`);
    }
}

/**
 * The auth modal, titled "Sign in" or "Sign up". The header buttons and the
 * auth guard open it. The account dialog is a separate dialog, so this is the
 * modal's own testid and not the generic dialog role.
 */
export function authDialog(page: Page) {
    return page.getByTestId('auth-modal');
}

/** Open the register form from the header on the landing page. */
export async function openRegisterModal(page: Page): Promise<void> {
    await page.goto('/');
    await page.getByTestId('header-register-button').click();
}

/** Register through the auth modal opened from the header. */
export async function registerViaUi(page: Page, username: string, password: string): Promise<void> {
    await openRegisterModal(page);
    const dialog = authDialog(page);
    await expect(dialog).toBeVisible({ timeout: TIMEOUTS.ui });
    await dialog.getByTestId('auth-username-input').fill(username);
    await dialog.getByTestId('auth-password-input').fill(password);
    await dialog.getByTestId('auth-submit').click();
    await expect(dialog).toBeHidden({ timeout: TIMEOUTS.ui });
}

/**
 * Log in through the auth modal. Without `guardedPath` the header button
 * opens it. With one, a logged-out visit to that guarded route opens it, and
 * a successful login returns the visitor to that route.
 */
export async function loginViaUi(
    page: Page,
    username: string,
    password: string,
    options: { guardedPath?: string } = {},
): Promise<void> {
    if (options.guardedPath) {
        await page.goto(options.guardedPath);
    } else {
        await page.goto('/');
        await page.getByTestId('header-login-button').click();
    }
    const dialog = authDialog(page);
    await expect(dialog).toBeVisible({ timeout: TIMEOUTS.ui });
    await dialog.getByTestId('auth-username-input').fill(username);
    await dialog.getByTestId('auth-password-input').fill(password);
    await dialog.getByTestId('auth-submit').click();
    await expect(dialog).toBeHidden({ timeout: TIMEOUTS.ui });
}

/** The account dialog, reached through the /account route. */
export async function openAccountDialog(page: Page) {
    await page.goto('/account');
    const dialog = page.getByTestId('account-dialog');
    await expect(dialog).toBeVisible({ timeout: TIMEOUTS.ui });
    return dialog;
}

/** The room settings dialog, opened from the sidebar's Room settings icon. */
export async function openRoomSettings(page: Page) {
    await page.getByTestId('room-sidebar-settings-button').click();
    const dialog = page.getByTestId('room-settings-dialog');
    await expect(dialog).toBeVisible({ timeout: TIMEOUTS.ui });
    return dialog;
}

/**
 * Delete room, from the Danger zone of the room settings dialog. Returns the
 * slug confirmation dialog that the delete opens.
 */
export async function openDeleteRoomDialog(page: Page) {
    const settings = await openRoomSettings(page);
    await settings.getByTestId('room-settings-delete-button').click();
    const dialog = page.getByTestId('delete-room-dialog');
    await expect(dialog).toBeVisible({ timeout: TIMEOUTS.ui });
    return dialog;
}

/** Pick a select option by the select trigger's testid and the option's testid. */
export async function chooseSelectOption(
    page: Page,
    triggerTestId: string,
    optionTestId: string,
): Promise<void> {
    await page.getByTestId(triggerTestId).click();
    await page.getByTestId(optionTestId).click();
}

/** Wait until the room player has a media element and return its state. */
export async function expectMedia(page: Page) {
    await expect
        .poll(async () => (await mediaState(page))?.src ?? '', { timeout: TIMEOUTS.resolve })
        .not.toBe('');
    return mediaState(page);
}

/**
 * Wait until the room player really plays: the media element's clock advances
 * (or a short fixture already reached its end). Start playback first.
 */
export async function expectPlaying(page: Page): Promise<void> {
    const before = (await mediaState(page))?.currentTime ?? 0;
    await expect
        .poll(
            async () => {
                const state = await mediaState(page);
                return state !== null && (state.ended || state.currentTime > before + 0.3);
            },
            { timeout: TIMEOUTS.playback },
        )
        .toBe(true);
}

/** Gives every playlist item of each room snapshot an author (the fixtures have none). */
function withAuthor(message: string | Buffer): string | Buffer {
    if (typeof message !== 'string') {
        return message;
    }
    const parsed = parseMessage(message);
    if (parsed === null || parsed.type !== 'room:snapshot') {
        return message;
    }
    const payload = isRecord(parsed.payload) ? parsed.payload : {};
    addAuthors(parsed, payload);
    return JSON.stringify(parsed);
}

function parseMessage(message: string): Record<string, unknown> | null {
    try {
        return JSON.parse(message) as Record<string, unknown>;
    } catch {
        return null;
    }
}

function isRecord(value: unknown): value is Record<string, unknown> {
    return typeof value === 'object' && value !== null;
}

function addAuthors(parsed: Record<string, unknown>, payload: Record<string, unknown>): void {
    // The playlist sits under payload.state (older shapes: payload or the frame).
    const frames = [parsed, payload, payload.state, parsed.state].filter(isRecord);
    for (const frame of frames) {
        if (Array.isArray(frame.playlist)) {
            for (const item of frame.playlist as Record<string, unknown>[]) {
                item.author = 'Test Channel';
            }
        }
    }
}

export async function routeAuthor(page: Page): Promise<void> {
    await page.routeWebSocket(/\/api\/ws/, (ws) => {
        const server = ws.connectToServer();
        ws.onMessage((message) => server.send(message));
        server.onMessage((message) => ws.send(withAuthor(message)));
    });
}

// A deleted room stays deleted. The viewer's player, embed and control pages
// say so, and no reconnect sends room:join again. A join that names a missing
// room is refused (room_not_found) and never creates it, so reopening the URL
// of a deleted room lands on the deleted state too.
import { type BrowserContext, type Page, expect, test } from '@playwright/test';

import { MEDIA, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, expectReady, openDeleteRoomDialog } from './support/helpers';

/** What one page sent and was answered: its room:join frames and rejections. */
interface SocketWatch {
    joins: unknown[];
    rejections: string[];
}

/** One viewer surface watched after the room was deleted. */
interface WatchedSurface {
    surface: string;
    viewerPage: Page;
    watch: SocketWatch;
}

/** Record the room:join frames a page sends and the join rejections it gets; every frame still reaches the server. */
async function watchSocket(page: Page): Promise<SocketWatch> {
    const watch: SocketWatch = { joins: [], rejections: [] };
    await page.routeWebSocket(/\/api\/ws/, (ws) => {
        const server = ws.connectToServer();
        ws.onMessage((message) => {
            if (typeof message === 'string' && isJoinFrame(message)) {
                watch.joins.push(message);
            }
            server.send(message);
        });
        server.onMessage((message) => {
            if (typeof message === 'string') {
                const reason = joinRejectionReason(message);
                if (reason !== null) {
                    watch.rejections.push(reason);
                }
            }
            ws.send(message);
        });
    });
    return watch;
}

function isJoinFrame(raw: string): boolean {
    try {
        return (JSON.parse(raw) as { type?: unknown }).type === 'room:join';
    } catch {
        return false;
    }
}

/** The reason of a room:join:rejected frame, or null for any other frame. */
function joinRejectionReason(raw: string): string | null {
    try {
        const frame = JSON.parse(raw) as {
            type?: unknown;
            reason?: unknown;
            payload?: { reason?: unknown };
        };
        if (frame.type !== 'room:join:rejected') {
            return null;
        }
        const reason = frame.reason ?? frame.payload?.reason;
        return typeof reason === 'string' ? reason : null;
    } catch {
        return null;
    }
}

async function enterRoomWithMedia(page: Page): Promise<string> {
    const roomId = await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    return roomId;
}

async function openSurface(
    viewer: BrowserContext,
    roomId: string,
    surface: string,
): Promise<WatchedSurface> {
    const viewerPage = await viewer.newPage();
    const watch = await watchSocket(viewerPage);
    await viewerPage.goto(`/room/${roomId}/${surface}`);
    await expect.poll(() => watch.joins.length, { timeout: TIMEOUTS.ui }).toBe(1);
    return { surface, viewerPage, watch };
}

async function watchSurfaces(viewer: BrowserContext, roomId: string): Promise<WatchedSurface[]> {
    const watched: WatchedSurface[] = [];
    for (const surface of ['player', 'embed', 'control']) {
        watched.push(await openSurface(viewer, roomId, surface));
    }
    return watched;
}

async function deleteRoom(page: Page, roomId: string): Promise<void> {
    const dialog = await openDeleteRoomDialog(page);
    await dialog.getByTestId('room-delete-slug').fill(roomId);
    await dialog.getByTestId('room-delete-confirm').click();
    await expect(page).toHaveURL(/\/$/, { timeout: TIMEOUTS.ui });
}

async function expectDeletedMessage(watched: WatchedSurface[]): Promise<void> {
    for (const { surface, viewerPage } of watched) {
        // oxlint-disable-next-line e2e/no-content-assertions -- server-defined room state text; the only signal
        await expect(
            viewerPage.getByTestId('room-error-message'),
            `${surface} page shows the deletion`,
        ).toHaveText('This room was deleted.', { timeout: TIMEOUTS.ui });
    }
}

function expectNoRejoin(watched: WatchedSurface[]): void {
    for (const { surface, watch } of watched) {
        expect(watch.joins.length, `${surface} page sent no join after the deletion`).toBe(1);
    }
}

async function expectRoomPageRefused(roomPage: Page, roomWatch: SocketWatch): Promise<void> {
    await expect(roomPage.getByTestId('room-not-found-toast')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await expect(roomPage).toHaveURL(/\/$/, { timeout: TIMEOUTS.ui });
    await expect(roomPage.getByTestId('room-player')).toHaveCount(0);
    expect(roomWatch.rejections, 'the room page was refused as room_not_found').toEqual([
        'room_not_found',
    ]);
}

async function expectSurfaceRefused(
    viewer: BrowserContext,
    roomId: string,
    surface: string,
): Promise<void> {
    const viewerPage = await viewer.newPage();
    const watch = await watchSocket(viewerPage);
    await viewerPage.goto(`/room/${roomId}/${surface}`);
    // oxlint-disable-next-line e2e/no-content-assertions -- server-defined room state text; the only signal
    await expect(
        viewerPage.getByTestId('room-error-message'),
        `${surface} page says the room does not exist`,
    ).toHaveText('This room does not exist.', { timeout: TIMEOUTS.ui });
    await expect.poll(() => watch.rejections, { timeout: TIMEOUTS.ui }).toEqual(['room_not_found']);
    expect(watch.joins.length, `${surface} page joined once`).toBe(1);
}

test('a deleted room is not recreated by a reconnect, and each viewer surface says so', async ({
    page,
    browser,
}) => {
    const roomId = await enterRoomWithMedia(page);

    const viewer = await browser.newContext();
    const watched = await watchSurfaces(viewer, roomId);

    await deleteRoom(page, roomId);
    await expectDeletedMessage(watched);

    // The reconnect backoff starts at about 500 ms: wait past it, then check
    // that no page sent room:join again.
    await page.waitForTimeout(2000);
    expectNoRejoin(watched);

    await viewer.close();
});

test('a deleted room stays deleted when its URL is reopened', async ({ page, browser }) => {
    const roomId = await createRandomRoom(page);
    await deleteRoom(page, roomId);

    const viewer = await browser.newContext();

    // The room page: the join is refused, the not-found state is shown, and the
    // viewer lands on the landing page. The room is not recreated.
    const roomPage = await viewer.newPage();
    const roomWatch = await watchSocket(roomPage);
    await roomPage.goto(`/room/${roomId}`);
    await expectRoomPageRefused(roomPage, roomWatch);

    // The player, embed and control pages opened on the same URL say so too.
    for (const surface of ['player', 'embed', 'control']) {
        await expectSurfaceRefused(viewer, roomId, surface);
    }

    await viewer.close();
});

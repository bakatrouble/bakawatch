// Room header: the room title is the room name only; the media's author sits
// bold in the status group beside the media title, with a separator only when
// both exist; the Copy room link button is icon-only.
import { expect, type Page, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, expectReady, roomIdFromUrl } from './support/helpers';

/** Gives every playlist item of each room snapshot an author (the fixtures have none). */
function withAuthor(message: string | Buffer): string | Buffer {
    if (typeof message !== 'string') {
        return message;
    }
    let parsed: Record<string, unknown>;
    try {
        parsed = JSON.parse(message) as Record<string, unknown>;
    } catch {
        return message;
    }
    if (parsed.type !== 'room:snapshot') {
        return message;
    }
    const payload =
        typeof parsed.payload === 'object' && parsed.payload !== null
            ? (parsed.payload as Record<string, unknown>)
            : {};
    // The playlist sits under payload.state (older shapes: payload or the frame).
    const frames = [parsed, payload, payload.state, parsed.state].filter(
        (frame): frame is Record<string, unknown> => typeof frame === 'object' && frame !== null,
    );
    for (const frame of frames) {
        if (Array.isArray(frame.playlist)) {
            for (const item of frame.playlist as Record<string, unknown>[]) {
                item.author = 'Test Channel';
            }
        }
    }
    return JSON.stringify(parsed);
}

async function routeAuthor(page: Page): Promise<void> {
    await page.routeWebSocket(/\/api\/ws/, (ws) => {
        const server = ws.connectToServer();
        ws.onMessage((message) => server.send(message));
        server.onMessage((message) => ws.send(withAuthor(message)));
    });
}

test('room title is the room name and the copy link button is icon-only', async ({
    page,
    context,
}) => {
    const roomId = await createRandomRoom(page);
    await context.grantPermissions(['clipboard-read', 'clipboard-write'], {
        origin: new URL(page.url()).origin,
    });

    const title = page.locator('h1.room-header-title');
    await expect(title).toHaveText(`Room ${roomId}`);
    await expect(page.locator('.room-header-author')).toHaveCount(0);
    // No media: the status group has the title placeholder and no separator.
    const status = page.locator('.room-header-status');
    await expect(status).toContainText('None');
    await expect(status).not.toContainText('–');

    const copy = page.getByRole('button', { name: 'Copy room link', exact: true });
    await expect(copy).toBeVisible();
    await expect(copy).toHaveAttribute('title', 'Copy room link');
    // Icon only: the button has no text node besides its svg icon.
    await expect(copy).toHaveText('');

    await copy.click();
    await expect(copy).toHaveAttribute('title', 'Copied');
    await expect(copy).toHaveText('');
    await expect(copy).toHaveAccessibleName('Copy room link');
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    expect(copied).toBe(`${new URL(page.url()).origin}/room/${roomIdFromUrl(page)}`);
});

test('the media author is bold beside the media title, never in the room title', async ({
    page,
}) => {
    await routeAuthor(page);
    const roomId = await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);

    const title = page.locator('h1.room-header-title');
    await expect(title).toHaveText(`Room ${roomId}`);
    await expect(title.locator('.room-header-author')).toHaveCount(0);

    const author = page.locator('.room-header-author');
    await expect(author).toHaveText('Test Channel', { timeout: TIMEOUTS.ui });
    // Music-style "Artist – Title": a bold author, a separator, the title.
    const status = page.locator('.room-header-status');
    await expect(status).toContainText('Test Channel');
    await expect(status).toContainText('–');
    await expect(status.locator('.room-header-media-link')).toContainText('short.webm');
    const weight = await author.evaluate((el) => getComputedStyle(el).fontWeight);
    expect(Number(weight)).toBeGreaterThanOrEqual(600);
    // The author is plain text next to the title's link, not part of it.
    await expect(page.locator('.room-header-media-link .room-header-author')).toHaveCount(0);
});

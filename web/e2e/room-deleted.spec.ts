// A deleted room stays deleted. The viewer's player, embed and control pages
// say so, and no reconnect sends room:join again: a join that names a missing
// room creates it under the viewer's account.
import { expect, type Page, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, expectReady, openDeleteRoomDialog } from './support/helpers';

/** Record the room:join frames a page sends; every frame still reaches the server. */
async function watchJoins(page: Page): Promise<unknown[]> {
    const joins: unknown[] = [];
    await page.routeWebSocket(/\/api\/ws/, (ws) => {
        const server = ws.connectToServer();
        ws.onMessage((message) => {
            if (typeof message === 'string' && isJoinFrame(message)) {
                joins.push(message);
            }
            server.send(message);
        });
        server.onMessage((message) => ws.send(message));
    });
    return joins;
}

function isJoinFrame(raw: string): boolean {
    try {
        return (JSON.parse(raw) as { type?: unknown }).type === 'room:join';
    } catch {
        return false;
    }
}

test('a deleted room is not recreated by a reconnect, and each viewer surface says so', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);

    const viewer = await browser.newContext();
    const watched: Array<{ surface: string; viewerPage: Page; joins: unknown[] }> = [];
    for (const surface of ['player', 'embed', 'control']) {
        const viewerPage = await viewer.newPage();
        const joins = await watchJoins(viewerPage);
        await viewerPage.goto(`/room/${roomId}/${surface}`);
        await expect.poll(() => joins.length, { timeout: TIMEOUTS.ui }).toBe(1);
        watched.push({ surface, viewerPage, joins });
    }

    const dialog = await openDeleteRoomDialog(page);
    await dialog.getByRole('textbox', { name: 'confirm slug' }).fill(roomId);
    await dialog.getByRole('button', { name: 'Delete room' }).click();
    await expect(page).toHaveURL(/\/$/, { timeout: TIMEOUTS.ui });

    for (const { surface, viewerPage } of watched) {
        await expect(
            viewerPage.getByText('This room was deleted.', { exact: true }),
            `${surface} page shows the deletion`,
        ).toBeVisible({ timeout: TIMEOUTS.ui });
    }

    // The reconnect backoff starts at about 500 ms: wait past it, then check
    // that no page sent room:join again.
    await page.waitForTimeout(2_000);
    for (const { surface, joins } of watched) {
        expect(joins.length, `${surface} page sent no join after the deletion`).toBe(1);
    }

    await viewer.close();
});

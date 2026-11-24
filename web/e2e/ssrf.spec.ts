import { expect, test } from '@playwright/test';
import { BLOCKED_URL, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom } from './support/helpers';

// Known bug: the add form swallows a refused add. `usePlaylist.addUrl` catches
// the error and returns false; neither the panel nor the room page renders an
// error, so pasting a blocked URL looks like nothing happened. The assertion
// below is the behaviour users need (the requirement for this scenario).
test.fixme('a private-network URL shows a visible error in the add form', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, BLOCKED_URL);
    await expect(page.getByText(/blocked|refused|not allowed/i)).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
});

test('a private-network URL is refused by the playlist REST surface', async ({ page }) => {
    await createRandomRoom(page);
    const roomId = /\/room\/([^/?#]+)/.exec(page.url())?.[1] ?? '';
    const identity = await page.evaluate(() => ({
        uid: window.localStorage.getItem('bakawatch.anon.uid'),
        secret: window.localStorage.getItem('bakawatch.anon.secret'),
    }));
    expect(identity.uid).not.toBeNull();

    const response = await page.request.post(`/api/rooms/${roomId}/playlist/items`, {
        data: {
            url: BLOCKED_URL,
            identity: { userId: identity.uid, userSecret: identity.secret },
        },
    });
    expect(response.status()).toBe(400);
    const body = (await response.json()) as { type?: string; detail?: string };
    expect(body.type).toContain('ssrf_blocked');
    expect(body.detail ?? '').toMatch(/blocked/i);

    // Nothing was queued.
    await expect(page.getByLabel('playlist')).toContainText('No items yet.');
});

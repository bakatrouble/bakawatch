import { expect, test } from '@playwright/test';

import { BLOCKED_URL, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, playlistRows } from './support/helpers';

test('a private-network URL is refused under the add form and the URL is kept', async ({
    page,
}) => {
    await createRandomRoom(page);
    await addMedia(page, BLOCKED_URL);
    // The refusal is a toast now, not text under the form.
    // oxlint-disable-next-line e2e/no-content-assertions -- the refusal copy is server-defined
    await expect(page.getByText('not allowed on this server')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await expect(page.getByTestId('playlist-media-url-input')).toHaveValue(BLOCKED_URL);
});

test('a private-network URL is refused by the playlist REST surface', async ({ page }) => {
    await createRandomRoom(page);
    const roomId = /\/room\/(?<roomId>[^/?#]+)/.exec(page.url())?.groups?.roomId ?? '';
    const identity = await page.evaluate(() => ({
        secret: window.localStorage.getItem('bakawatch.anon.secret'),
        uid: window.localStorage.getItem('bakawatch.anon.uid'),
    }));
    expect(identity.uid).not.toBeNull();

    const response = await page.request.post(`/api/rooms/${roomId}/playlist/items`, {
        data: {
            identity: { userId: identity.uid, userSecret: identity.secret },
            url: BLOCKED_URL,
        },
    });
    expect(response.status()).toBe(400);
    const body = (await response.json()) as { type?: string };
    expect(body.type).toContain('ssrf_blocked');

    // Nothing was queued.
    await expect(playlistRows(page)).toHaveCount(0);
});

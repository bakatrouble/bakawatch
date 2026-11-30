import { expect, test } from '@playwright/test';
import { BLOCKED_URL, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, playlistRows } from './support/helpers';

test('a private-network URL is refused under the add form and the URL is kept', async ({
    page,
}) => {
    await createRandomRoom(page);
    await addMedia(page, BLOCKED_URL);
    const addError = page.getByTestId('playlist-add-error');
    await expect(addError).toBeVisible({ timeout: TIMEOUTS.ui });
    // eslint-disable-next-line no-restricted-syntax -- the refusal copy is server-defined
    await expect(addError).toContainText('not allowed on this server');
    await expect(page.getByTestId('playlist-media-url-input')).toHaveValue(BLOCKED_URL);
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
    const body = (await response.json()) as { type?: string };
    expect(body.type).toContain('ssrf_blocked');

    // Nothing was queued.
    await expect(playlistRows(page)).toHaveCount(0);
});

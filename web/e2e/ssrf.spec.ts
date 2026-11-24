import { expect, test } from '@playwright/test';
import { BLOCKED_URL, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom } from './support/helpers';

test('a private-network URL shows the refusal under the add form and keeps the URL', async ({
    page,
}) => {
    await createRandomRoom(page);
    await addMedia(page, BLOCKED_URL);
    const alert = page.getByRole('alert').filter({ hasText: 'not allowed on this server' });
    await expect(alert).toBeVisible({ timeout: TIMEOUTS.ui });
    await expect(alert).toContainText('10.0.0.1');
    await expect(page.getByRole('textbox', { name: 'media url', exact: true })).toHaveValue(
        BLOCKED_URL,
    );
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

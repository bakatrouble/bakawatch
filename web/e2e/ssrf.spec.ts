import { randomBytes, randomUUID } from 'node:crypto';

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
    // The anonymous pair is held in page memory, not browser storage, so the
    // test mints its own owner pair and creates the room with it.
    const identity = { secret: randomBytes(24).toString('base64url'), uid: randomUUID() };
    const owner = { userId: identity.uid, userSecret: identity.secret };
    const created = await page.request.post('/api/rooms', { data: { identity: owner } });
    expect(created.ok()).toBe(true);
    const { roomId } = (await created.json()) as { roomId: string };

    const response = await page.request.post(`/api/rooms/${roomId}/playlist/items`, {
        data: { identity: owner, url: BLOCKED_URL },
    });
    expect(response.status()).toBe(400);
    const body = (await response.json()) as { type?: string };
    expect(body.type).toContain('ssrf_blocked');

    // Nothing was queued.
    await page.goto(`/room/${roomId}`);
    await expect(playlistRows(page)).toHaveCount(0);
});

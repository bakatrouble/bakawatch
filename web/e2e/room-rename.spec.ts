import { type Page, expect, test } from '@playwright/test';

import { TIMEOUTS } from './support/config';
import { openRoomSettings, recordSocketFrames, registerViaApi, uniqueTag } from './support/helpers';

// The room's surfaces that are not the room page: the player, the embed and
// the control pages. Each one joins the room as a viewer and must follow a
// slug rename like the room page does.
const SURFACES = ['player', 'embed', 'control'] as const;

/** Whether the page's socket has received the join reply (room:snapshot). */
function hasJoined(frames: string[]): boolean {
    return frames.some((frame) => frame.startsWith('<') && frame.includes('"room:snapshot"'));
}

test('a slug rename moves the player, embed and control pages to the new slug', async ({
    page,
    browser,
}) => {
    const slug = uniqueTag('surfaces');
    await registerViaApi(page.context());
    await page.goto('/');
    await page.getByTestId('landing-room-input').fill(slug);
    await page.getByTestId('landing-go-button').click();
    await expect(page).toHaveURL(new RegExp(`/room/${slug}$`), { timeout: TIMEOUTS.ui });

    const viewer = await browser.newContext();
    const surfaces: { name: (typeof SURFACES)[number]; frames: string[]; page: Page }[] = [];
    for (const name of SURFACES) {
        const surfacePage = await viewer.newPage();
        const frames = recordSocketFrames(surfacePage);
        await surfacePage.goto(`/room/${slug}/${name}`);
        surfaces.push({ frames, name, page: surfacePage });
    }
    // The rename is sent only to sockets already joined on the old slug.
    for (const surface of surfaces) {
        await expect.poll(() => hasJoined(surface.frames), { timeout: TIMEOUTS.ui }).toBe(true);
    }

    const settings = await openRoomSettings(page);
    const nextSlug = uniqueTag('surfaces-moved');
    await settings.getByTestId('room-settings-slug-input').fill(nextSlug);
    await settings.getByTestId('room-settings-save-slug').click();
    await expect(page).toHaveURL(new RegExp(`/room/${nextSlug}$`), { timeout: TIMEOUTS.ui });

    for (const surface of surfaces) {
        await expect(surface.page).toHaveURL(new RegExp(`/room/${nextSlug}/${surface.name}$`), {
            timeout: TIMEOUTS.ui,
        });
    }
    await viewer.close();
});

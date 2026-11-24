// Room header: the room title is the room name only, and the Copy room link
// button is icon-only with its accessible name kept.
import { expect, test } from '@playwright/test';
import { createRandomRoom, roomIdFromUrl } from './support/helpers';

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

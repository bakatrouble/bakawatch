import { expect, type Page, test } from '@playwright/test';
import { TIMEOUTS } from './support/config';
import { createRandomRoom, joinRoom } from './support/helpers';

// The viewer strip of one page (the room sidebar's "Viewers" region).
function viewers(page: Page) {
    return page.getByRole('region', { name: 'Viewers' });
}

// The display name this page's own row shows (the row with the "You" dot).
async function ownName(page: Page): Promise<string> {
    const name = viewers(page).locator(
        '.room-presence-user:has([aria-label="You"]) .room-presence-name',
    );
    await expect(name).toHaveCount(1, { timeout: TIMEOUTS.ui });
    return ((await name.textContent()) ?? '').trim();
}

// The menu trigger on another viewer's row, named by that viewer.
function actionsFor(page: Page, name: string) {
    return viewers(page).getByRole('button', { name: `Actions for ${name}`, exact: true });
}

function mediaUrl(page: Page) {
    return page.getByRole('textbox', { name: 'media url', exact: true });
}

test('the owner makes a guest a moderator from the viewer menu', async ({ page, browser }) => {
    const roomId = await createRandomRoom(page);
    const ownerName = await ownName(page);

    const guest = await browser.newContext();
    const guestPage = await guest.newPage();
    await joinRoom(guestPage, roomId);
    const guestName = await ownName(guestPage);
    await expect(mediaUrl(guestPage)).toHaveCount(0);
    await expect(viewers(page).locator('.room-presence-total')).toHaveAttribute(
        'aria-label',
        '2 viewers',
        { timeout: TIMEOUTS.ui },
    );
    // The owner's own row carries no menu.
    await expect(actionsFor(page, ownerName)).toHaveCount(0);

    await actionsFor(page, guestName).click();
    const moderatorItem = page.getByRole('menuitemcheckbox', { name: 'Moderator', exact: true });
    await expect(moderatorItem).toHaveAttribute('aria-checked', 'false');
    await moderatorItem.click();

    // The guest's client learns the new role from the server and gains the add form.
    await expect(mediaUrl(guestPage)).toBeVisible({ timeout: TIMEOUTS.ui });

    await actionsFor(page, guestName).click();
    await expect(
        page.getByRole('menuitemcheckbox', { name: 'Moderator', exact: true }),
    ).toHaveAttribute('aria-checked', 'true');
    await page.keyboard.press('Escape');

    await guest.close();
});

test('a moderator removes a guest: the guest is told and the viewer count drops', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);
    const ownerName = await ownName(page);

    const moderator = await browser.newContext();
    const moderatorPage = await moderator.newPage();
    await joinRoom(moderatorPage, roomId);
    const moderatorName = await ownName(moderatorPage);

    const guest = await browser.newContext();
    const guestPage = await guest.newPage();
    await joinRoom(guestPage, roomId);
    const guestName = await ownName(guestPage);

    const total = viewers(page).locator('.room-presence-total');
    await expect(total).toHaveAttribute('aria-label', '3 viewers', { timeout: TIMEOUTS.ui });

    await actionsFor(page, moderatorName).click();
    await page.getByRole('menuitemcheckbox', { name: 'Moderator', exact: true }).click();
    await expect(mediaUrl(moderatorPage)).toBeVisible({ timeout: TIMEOUTS.ui });

    // A moderator's menu offers the kick on guests only: none on the owner
    // or on the moderator's own row, and no role toggle.
    const modViewers = moderatorPage.getByRole('region', { name: 'Viewers' });
    await expect(
        modViewers.getByRole('button', { name: `Actions for ${ownerName}`, exact: true }),
    ).toHaveCount(0);
    await expect(
        modViewers.getByRole('button', { name: `Actions for ${moderatorName}`, exact: true }),
    ).toHaveCount(0);

    await actionsFor(moderatorPage, guestName).click();
    await expect(
        moderatorPage.getByRole('menuitemcheckbox', { name: 'Moderator', exact: true }),
    ).toHaveCount(0);
    await moderatorPage.getByRole('menuitem', { name: 'Kick', exact: true }).click();

    await expect(guestPage).toHaveURL(/\/$/, { timeout: TIMEOUTS.ui });
    // Exact match: the toast's live-region copy starts with "Notification".
    await expect(
        guestPage.getByText('You were removed from this room', { exact: true }),
    ).toBeVisible({ timeout: TIMEOUTS.ui });
    await expect(total).toHaveAttribute('aria-label', '2 viewers', { timeout: TIMEOUTS.ui });

    // A kick is not a block: the guest may join the room again at once.
    await joinRoom(guestPage, roomId);
    await expect(total).toHaveAttribute('aria-label', '3 viewers', { timeout: TIMEOUTS.ui });

    await moderator.close();
    await guest.close();
});

test('a guest sees the viewer list without any menu', async ({ page, browser }) => {
    const roomId = await createRandomRoom(page);
    const ownerName = await ownName(page);

    const guest = await browser.newContext();
    const guestPage = await guest.newPage();
    await joinRoom(guestPage, roomId);
    await ownName(guestPage);

    const guestViewers = viewers(guestPage);
    await expect(guestViewers.locator('.room-presence-total')).toHaveAttribute(
        'aria-label',
        '2 viewers',
        { timeout: TIMEOUTS.ui },
    );
    await expect(guestViewers.getByRole('button')).toHaveCount(0);
    await expect(guestViewers.getByText(ownerName, { exact: true })).toBeVisible();

    await guest.close();
});

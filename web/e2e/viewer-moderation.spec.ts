import { expect, type Page, test } from '@playwright/test';
import { TIMEOUTS } from './support/config';
import { createRandomRoom, joinRoom } from './support/helpers';

// The viewer strip of one page (the room sidebar's viewers section).
function viewers(page: Page) {
    return page.getByTestId('room-viewers');
}

// The row this page's own viewer entry is (the row with the "You" dot).
function selfRow(page: Page) {
    return viewers(page)
        .getByTestId('room-presence-row')
        .filter({ has: page.getByTestId('room-presence-self') });
}

// The display name this page's own row shows.
async function ownName(page: Page): Promise<string> {
    const name = selfRow(page).getByTestId('room-presence-name');
    await expect(name).toHaveCount(1, { timeout: TIMEOUTS.ui });
    return ((await name.textContent()) ?? '').trim();
}

// The menu trigger on another viewer's row, named by that viewer.
function actionsFor(page: Page, name: string) {
    return viewers(page).getByTestId(`room-presence-actions-${name}`);
}

function mediaUrl(page: Page) {
    return page.getByTestId('playlist-media-url-input');
}

test('the owner makes a guest a co-host from the viewer menu', async ({ page, browser }) => {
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
    const cohostItem = page.getByTestId('room-presence-role-cohost');
    await expect(cohostItem).toHaveAttribute('aria-checked', 'false');
    await cohostItem.click();

    // The guest's client learns the new role from the server and gains the add form.
    await expect(mediaUrl(guestPage)).toBeVisible({ timeout: TIMEOUTS.ui });

    await actionsFor(page, guestName).click();
    await expect(page.getByTestId('room-presence-role-cohost')).toHaveAttribute(
        'aria-checked',
        'true',
    );
    await page.keyboard.press('Escape');

    await guest.close();
});

test('a co-host gets no viewer menu; the owner removes a guest: the guest is sent home and the viewer count drops', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);
    const ownerName = await ownName(page);

    const cohost = await browser.newContext();
    const cohostPage = await cohost.newPage();
    await joinRoom(cohostPage, roomId);
    const cohostName = await ownName(cohostPage);

    const guest = await browser.newContext();
    const guestPage = await guest.newPage();
    await joinRoom(guestPage, roomId);
    const guestName = await ownName(guestPage);

    const total = viewers(page).locator('.room-presence-total');
    await expect(total).toHaveAttribute('aria-label', '3 viewers', { timeout: TIMEOUTS.ui });

    await actionsFor(page, cohostName).click();
    await page.getByTestId('room-presence-role-cohost').click();
    await expect(mediaUrl(cohostPage)).toBeVisible({ timeout: TIMEOUTS.ui });

    // A co-host has no viewer menu at all: no kick, no role change, on anyone.
    const modViewers = viewers(cohostPage);
    for (const name of [ownerName, cohostName, guestName]) {
        await expect(modViewers.getByTestId(`room-presence-actions-${name}`)).toHaveCount(0);
    }

    // The owner removes the guest.
    await actionsFor(page, guestName).click();
    await page.getByTestId('room-presence-kick').click();

    await expect(guestPage).toHaveURL(/\/$/, { timeout: TIMEOUTS.ui });
    await expect(total).toHaveAttribute('aria-label', '2 viewers', { timeout: TIMEOUTS.ui });

    // A kick is not a block: the guest may join the room again at once.
    await joinRoom(guestPage, roomId);
    await expect(total).toHaveAttribute('aria-label', '3 viewers', { timeout: TIMEOUTS.ui });

    await cohost.close();
    await guest.close();
});

test('a guest sees the viewer list without any menu', async ({ page, browser }) => {
    const roomId = await createRandomRoom(page);
    await ownName(page);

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
    // The other row is the owner's: it is listed, and it is not this guest's own.
    const ownerRow = guestViewers
        .getByTestId('room-presence-row')
        .filter({ hasNot: guestPage.getByTestId('room-presence-self') });
    await expect(ownerRow).toHaveCount(1);
    await expect(ownerRow.getByTestId('room-presence-name')).toBeVisible();

    await guest.close();
});

import { type Browser, type BrowserContext, type Page, expect, test } from '@playwright/test';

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

async function joinAsViewer(
    browser: Browser,
    roomId: string,
): Promise<{ context: BrowserContext; page: Page }> {
    const context = await browser.newContext();
    const page = await context.newPage();
    await joinRoom(page, roomId);
    return { context, page };
}

async function expectTotalLabel(page: Page, label: string): Promise<void> {
    await expect(viewers(page).locator('.room-presence-total')).toHaveAttribute(
        'aria-label',
        label,
        { timeout: TIMEOUTS.ui },
    );
}

async function setupRoomWithGuest(page: Page, browser: Browser) {
    const roomId = await createRandomRoom(page);
    const ownerName = await ownName(page);
    const guest = await joinAsViewer(browser, roomId);
    const guestName = await ownName(guest.page);
    return { guest, guestName, ownerName, roomId };
}

async function setupRoomWithCohostAndGuest(page: Page, browser: Browser) {
    const roomId = await createRandomRoom(page);
    const ownerName = await ownName(page);
    const cohost = await joinAsViewer(browser, roomId);
    const cohostName = await ownName(cohost.page);
    const guest = await joinAsViewer(browser, roomId);
    const guestName = await ownName(guest.page);
    return { cohost, cohostName, guest, guestName, ownerName, roomId };
}

async function makeCohost(page: Page, name: string): Promise<void> {
    await actionsFor(page, name).click();
    const cohostItem = page.getByTestId('room-presence-role-cohost');
    await expect(cohostItem).toHaveAttribute('aria-checked', 'false');
    await cohostItem.click();
}

async function promoteToCohost(page: Page, name: string, memberPage: Page): Promise<void> {
    await actionsFor(page, name).click();
    await page.getByTestId('room-presence-role-cohost').click();
    await expect(mediaUrl(memberPage)).toBeVisible({ timeout: TIMEOUTS.ui });
}

async function expectNoViewerMenus(page: Page, names: string[]): Promise<void> {
    // A co-host has no viewer menu at all: no kick, no role change, on anyone.
    const list = viewers(page);
    for (const name of names) {
        await expect(list.getByTestId(`room-presence-actions-${name}`)).toHaveCount(0);
    }
}

async function kickViewer(page: Page, name: string): Promise<void> {
    await actionsFor(page, name).click();
    await page.getByTestId('room-presence-kick').click();
}

async function expectKickedThenRejoin(owner: Page, guest: Page, roomId: string): Promise<void> {
    await expect(guest).toHaveURL(/\/$/, { timeout: TIMEOUTS.ui });
    await expectTotalLabel(owner, '2 viewers');
    // A kick is not a block: the guest may join the room again at once.
    await joinRoom(guest, roomId);
    await expectTotalLabel(owner, '3 viewers');
}

async function expectOnlyOwnerRow(guestPage: Page, ownerPage: Page): Promise<void> {
    const guestViewers = viewers(guestPage);
    await expectTotalLabel(guestPage, '2 viewers');
    await expect(guestViewers.getByRole('button')).toHaveCount(0);
    // The other row is the owner's: it is listed, and it is not this guest's own.
    const ownerRow = guestViewers
        .getByTestId('room-presence-row')
        .filter({ hasNot: ownerPage.getByTestId('room-presence-self') });
    await expect(ownerRow).toHaveCount(1);
    await expect(ownerRow.getByTestId('room-presence-name')).toBeVisible();
}

test('the owner makes a guest a co-host from the viewer menu', async ({ page, browser }) => {
    const { guest, guestName, ownerName } = await setupRoomWithGuest(page, browser);

    await expect(mediaUrl(guest.page)).toHaveCount(0);
    await expectTotalLabel(page, '2 viewers');
    // The owner's own row carries no menu.
    await expect(actionsFor(page, ownerName)).toHaveCount(0);

    await makeCohost(page, guestName);

    // The guest's client learns the new role from the server and gains the add form.
    await expect(mediaUrl(guest.page)).toBeVisible({ timeout: TIMEOUTS.ui });

    await actionsFor(page, guestName).click();
    await expect(page.getByTestId('room-presence-role-cohost')).toHaveAttribute(
        'aria-checked',
        'true',
    );
    await page.keyboard.press('Escape');

    await guest.context.close();
});

test('a co-host gets no viewer menu; the owner removes a guest: the guest is sent home and the viewer count drops', async ({
    page,
    browser,
}) => {
    const { cohost, cohostName, guest, guestName, ownerName, roomId } =
        await setupRoomWithCohostAndGuest(page, browser);

    await expectTotalLabel(page, '3 viewers');
    await promoteToCohost(page, cohostName, cohost.page);
    await expectNoViewerMenus(cohost.page, [ownerName, cohostName, guestName]);

    // The owner removes the guest.
    await kickViewer(page, guestName);
    await expectKickedThenRejoin(page, guest.page, roomId);

    await cohost.context.close();
    await guest.context.close();
});

test('a guest sees the viewer list without any menu', async ({ page, browser }) => {
    const { guest } = await setupRoomWithGuest(page, browser);
    await ownName(page);
    await ownName(guest.page);

    await expectOnlyOwnerRow(guest.page, page);

    await guest.context.close();
});

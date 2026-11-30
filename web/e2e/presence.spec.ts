import { type Browser, type Page, expect, test } from '@playwright/test';

import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    chooseSelectOption,
    createRandomRoom,
    expectReady,
    joinRoom,
    openRoomSettings,
} from './support/helpers';

const JOIN_PASSWORD = 'join-me-please';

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

test('a second context joins the viewer strip and leaving retires the entry', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);

    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);

    const ownerStrip = viewers(page);
    await expect(ownerStrip.getByTestId('room-presence-row')).toHaveCount(2, {
        timeout: TIMEOUTS.ui,
    });
    // Exactly one row in each strip is this tab's own entry.
    await expect(ownerStrip.getByTestId('room-presence-self')).toHaveCount(1);
    await expect(viewers(viewerPage).getByTestId('room-presence-self')).toHaveCount(1);

    // The server drops the closed socket's participant and fans out the
    // batch, so the strip updates without waiting for a staleness window.
    await viewer.close();
    await expect(ownerStrip.getByTestId('room-presence-row')).toHaveCount(1, {
        timeout: TIMEOUTS.ui,
    });
});

test('a viewer joining a room without media is counted and listed by name', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);

    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);

    const ownerStrip = viewers(page);
    await expect(ownerStrip.getByTestId('room-presence-row')).toHaveCount(2, {
        timeout: TIMEOUTS.ui,
    });
    // The name this viewer sees on its own row must be the name the owner's
    // strip shows for that viewer: no raw user id in either strip. The owner's
    // row for each viewer carries that viewer's name in its actions testid.
    const selfName = await ownName(viewerPage);
    expect(selfName).toBeTruthy();
    await expect(ownerStrip.getByTestId(`room-presence-actions-${selfName}`)).toHaveCount(1, {
        timeout: TIMEOUTS.ui,
    });
    await viewer.close();
});

async function expectNoOwnerControls(page: Page): Promise<void> {
    await expect(page.getByTestId('playlist-media-url-input')).toHaveCount(0);
    await expect(page.getByTestId('room-sidebar-settings-button')).toHaveCount(0);
    await expect(page.getByTestId('room-settings-delete-button')).toHaveCount(0);
}

async function expectCohostControls(page: Page): Promise<void> {
    await expect(page.getByTestId('playlist-media-url-input')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    // A co-host has no room settings at all (owner or site admin only), so no
    // Room settings button and no Delete room.
    await expect(page.getByTestId('room-sidebar-settings-button')).toHaveCount(0);
    await expect(page.getByTestId('room-settings-delete-button')).toHaveCount(0);
}

async function setJoinRoleToCohost(page: Page): Promise<void> {
    const settings = await openRoomSettings(page);
    await settings.getByTestId('room-settings-tab-security').click();
    await chooseSelectOption(
        page,
        'room-settings-join-role-select',
        'room-settings-join-role-option-cohost',
    );
    await settings.getByTestId('room-settings-done').click();
}

async function setJoinPassword(page: Page): Promise<void> {
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);

    const settings = await openRoomSettings(page);
    await settings.getByTestId('room-settings-tab-security').click();
    await settings.getByTestId('room-settings-join-password-input').fill(JOIN_PASSWORD);
    await settings.getByTestId('room-settings-set-password').click();
    // Clear is only enabled once a password is set.
    await expect(settings.getByTestId('room-settings-clear-password')).toBeEnabled({
        timeout: TIMEOUTS.ui,
    });
    await settings.getByTestId('room-settings-done').click();
}

async function enterPassword(visitorPage: Page): Promise<void> {
    // The wrong attempt's refusal is the only sync point for the answer.
    await visitorPage.getByTestId('room-password-input').fill('not-the-password');
    await visitorPage.getByTestId('room-password-submit').click();
    await expect(visitorPage.getByTestId('room-password-invalid')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });

    await visitorPage.getByTestId('room-password-input').fill(JOIN_PASSWORD);
    await visitorPage.getByTestId('room-password-submit').click();
    await expect(visitorPage.getByTestId('room-password-form')).toBeHidden({
        timeout: TIMEOUTS.ui,
    });
}

async function openPasswordRoom(visitorPage: Page, roomId: string): Promise<void> {
    await visitorPage.goto(`/room/${roomId}`);
    const prompt = visitorPage.getByTestId('room-password-form');
    await expect(prompt).toBeVisible({ timeout: TIMEOUTS.ui });
    await enterPassword(visitorPage);
    await expect(viewers(visitorPage).getByTestId('room-presence-row')).toHaveCount(2, {
        timeout: TIMEOUTS.ui,
    });
}

async function expectRoomReopensUnGated(browser: Browser, roomId: string): Promise<void> {
    const later = await browser.newContext();
    const laterPage = await later.newPage();
    await laterPage.goto(`/room/${roomId}`);
    await expect(viewers(laterPage)).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await expect(laterPage.getByTestId('room-password-form')).toHaveCount(0);
}

async function clearJoinPassword(page: Page): Promise<void> {
    const reopened = await openRoomSettings(page);
    await reopened.getByTestId('room-settings-tab-security').click();
    await reopened.getByTestId('room-settings-clear-password').click();
    // Clear is disabled again once the password is gone.
    await expect(reopened.getByTestId('room-settings-clear-password')).toBeDisabled({
        timeout: TIMEOUTS.ui,
    });
    await reopened.getByTestId('room-settings-done').click();
}

test('a guest gets no playlist form, settings or delete until the default role changes', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);

    const guest = await browser.newContext();
    const guestPage = await guest.newPage();
    await joinRoom(guestPage, roomId);

    await expectNoOwnerControls(guestPage);

    await setJoinRoleToCohost(page);

    const cohost = await browser.newContext();
    const cohostPage = await cohost.newPage();
    await joinRoom(cohostPage, roomId);
    await expectCohostControls(cohostPage);
});

test('a join password gates the room until it is cleared', async ({ page, browser }) => {
    const roomId = await createRandomRoom(page);
    await setJoinPassword(page);

    const visitor = await browser.newContext();
    const visitorPage = await visitor.newPage();
    await openPasswordRoom(visitorPage, roomId);

    await clearJoinPassword(page);

    await expectRoomReopensUnGated(browser, roomId);
});

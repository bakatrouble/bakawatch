import { type Browser, type Page, expect, test } from '@playwright/test';

import { ADMIN_PASSWORD, ADMIN_USERNAME, PASSWORD, TIMEOUTS } from './support/config';
import {
    authDialog,
    createRandomRoom,
    loginViaUi,
    registerViaApi,
    uniqueTag,
} from './support/helpers';

async function seedVictim(browser: Browser) {
    // A regular account with one room, created before the admin looks.
    const victimContext = await browser.newContext();
    const victimPage = await victimContext.newPage();
    const victim = await registerViaApi(victimContext, uniqueTag('victim'));
    const roomId = await createRandomRoom(victimPage);
    return { roomId, victim, victimContext };
}

async function expectAdminTables(
    page: Page,
    victimUsername: string,
    roomId: string,
): Promise<void> {
    // The users table lists both accounts; the rooms list carries the room.
    await expect(page.getByTestId(`admin-user-${victimUsername}`)).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await expect(page.getByTestId(`admin-user-${ADMIN_USERNAME}`)).toBeVisible();
    await expect(page.getByTestId(`admin-room-${roomId}`)).toBeVisible({ timeout: TIMEOUTS.ui });
}

async function disableAccount(page: Page, username: string): Promise<void> {
    // Disabling the account makes its login fail. Wait for the save, so the
    // login below cannot race the change.
    const disabled = page.waitForResponse(
        (res) => res.request().method() === 'PATCH' && res.url().includes('/api/admin/users/'),
    );
    await page.getByTestId(`admin-user-${username}`).getByRole('checkbox').click();
    expect((await disabled).status()).toBe(200);
}

async function expectLoginBlocked(browser: Browser, username: string): Promise<void> {
    const blocked = await browser.newContext();
    const blockedPage = await blocked.newPage();
    await blockedPage.goto('/admin');
    const dialog = authDialog(blockedPage);
    await dialog.getByTestId('auth-username-input').fill(username);
    await dialog.getByTestId('auth-password-input').fill(PASSWORD);
    await dialog.getByTestId('auth-submit').click();
    // The login is refused: the dialog stays open with its error.
    await expect(dialog.getByRole('alert')).toBeVisible({ timeout: TIMEOUTS.ui });
    await blocked.close();
}

async function changeRole(page: Page, username: string, role: string): Promise<void> {
    const adminRole = page.getByTestId(`admin-role-${username}`);
    await adminRole.click();
    await page.getByTestId(`admin-role-option-${role}`).click();
    // oxlint-disable-next-line e2e/no-content-assertions -- the selected role name is the state under test
    await expect(adminRole).toContainText(role, { timeout: TIMEOUTS.ui });
}

async function deleteRoomFromAdmin(page: Page, roomId: string): Promise<void> {
    // Deleting the room from the admin list removes it. Other tests own rooms
    // in the same room list, so target this room's delete control.
    await page.getByTestId(`admin-room-delete-${roomId}`).click();
    const confirm = page.getByTestId('delete-room-dialog');
    await confirm.getByTestId('room-delete-slug').fill(roomId);
    await confirm.getByTestId('room-delete-confirm').click();
    await expect(page.getByTestId(`admin-room-${roomId}`)).toHaveCount(0, {
        timeout: TIMEOUTS.ui,
    });
}

test('an admin sees users and rooms, disables a user, changes a role and deletes a room', async ({
    page,
    browser,
}) => {
    const { roomId, victim, victimContext } = await seedVictim(browser);

    await loginViaUi(page, ADMIN_USERNAME, ADMIN_PASSWORD);
    await page.goto('/admin');

    await expectAdminTables(page, victim.username, roomId);
    await disableAccount(page, victim.username);
    await expectLoginBlocked(browser, victim.username);

    await changeRole(page, victim.username, 'admin');
    await deleteRoomFromAdmin(page, roomId);

    await victimContext.close();
});

test('a non-admin account cannot reach the admin tables', async ({ page }) => {
    await registerViaApi(page.context(), uniqueTag('plain'));
    await page.goto('/admin');
    await expect(page).toHaveURL(/\/$/);
    await expect(page.getByTestId('admin-users-heading')).toHaveCount(0);
});

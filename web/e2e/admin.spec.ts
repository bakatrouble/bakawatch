import { expect, test } from '@playwright/test';
import { ADMIN_PASSWORD, ADMIN_USERNAME, PASSWORD, TIMEOUTS } from './support/config';
import {
    authDialog,
    createRandomRoom,
    loginViaUi,
    registerViaApi,
    uniqueTag,
} from './support/helpers';

test('an admin sees users and rooms, disables a user, changes a role and deletes a room', async ({
    page,
    browser,
}) => {
    // A regular account with one room, created before the admin looks.
    const victimContext = await browser.newContext();
    const victimPage = await victimContext.newPage();
    const victim = await registerViaApi(victimContext, uniqueTag('victim'));
    const roomId = await createRandomRoom(victimPage);

    await loginViaUi(page, ADMIN_USERNAME, ADMIN_PASSWORD);
    await page.goto('/admin');

    // The users table lists both accounts; the rooms list carries the room.
    await expect(page.getByTestId(`admin-user-${victim.username}`)).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await expect(page.getByTestId(`admin-user-${ADMIN_USERNAME}`)).toBeVisible();
    await expect(page.getByTestId(`admin-room-${roomId}`)).toBeVisible({ timeout: TIMEOUTS.ui });

    // Disabling the account makes its login fail. Wait for the save, so the
    // login below cannot race the change.
    const disabled = page.waitForResponse(
        (res) => res.request().method() === 'PATCH' && res.url().includes('/api/admin/users/'),
    );
    await page.getByTestId(`admin-user-${victim.username}`).getByRole('checkbox').click();
    expect((await disabled).status()).toBe(200);
    const blocked = await browser.newContext();
    const blockedPage = await blocked.newPage();
    await blockedPage.goto('/admin');
    const dialog = authDialog(blockedPage);
    await dialog.getByTestId('auth-username-input').fill(victim.username);
    await dialog.getByTestId('auth-password-input').fill(PASSWORD);
    await dialog.getByTestId('auth-submit').click();
    // The login is refused: the dialog stays open with its error.
    await expect(dialog.getByRole('alert')).toBeVisible({ timeout: TIMEOUTS.ui });
    await blocked.close();

    // Role changes land in the select.
    const adminRole = page.getByTestId(`admin-role-${victim.username}`);
    await adminRole.click();
    await page.getByTestId('admin-role-option-admin').click();
    // oxlint-disable-next-line e2e/no-content-assertions -- the selected role name is the state under test
    await expect(adminRole).toContainText('admin', { timeout: TIMEOUTS.ui });

    // Deleting the room from the admin list removes it. Other tests own rooms
    // in the same room list, so target this room's delete control.
    await page.getByTestId(`admin-room-delete-${roomId}`).click();
    const confirm = page.getByTestId('delete-room-dialog');
    await confirm.getByTestId('room-delete-slug').fill(roomId);
    await confirm.getByTestId('room-delete-confirm').click();
    await expect(page.getByTestId(`admin-room-${roomId}`)).toHaveCount(0, {
        timeout: TIMEOUTS.ui,
    });

    await victimContext.close();
});

test('a non-admin account cannot reach the admin tables', async ({ page }) => {
    await registerViaApi(page.context(), uniqueTag('plain'));
    await page.goto('/admin');
    await expect(page).toHaveURL(/\/$/);
    await expect(page.getByTestId('admin-users-heading')).toHaveCount(0);
});

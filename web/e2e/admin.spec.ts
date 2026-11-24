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
    await expect(page.getByRole('heading', { name: 'Admin' })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await expect(page.getByRole('heading', { name: 'Users' })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });

    // The users table lists both accounts; the rooms list carries the room.
    await expect(page.getByRole('cell', { name: victim.username, exact: true })).toBeVisible();
    await expect(page.getByRole('cell', { name: ADMIN_USERNAME, exact: true })).toBeVisible();
    const roomRow = page.getByText(new RegExp(`^${roomId}`));
    await expect(roomRow).toBeVisible({ timeout: TIMEOUTS.ui });

    // Disabling the account makes its login fail.
    await page.getByRole('checkbox', { name: `disabled for ${victim.username}` }).click();
    const blocked = await browser.newContext();
    const blockedPage = await blocked.newPage();
    await blockedPage.goto('/login');
    const dialog = authDialog(blockedPage);
    await dialog.getByRole('textbox', { name: 'Username' }).fill(victim.username);
    await dialog.getByRole('textbox', { name: 'Password' }).fill(PASSWORD);
    await dialog.getByRole('button', { name: 'Log in', exact: true }).click();
    await expect(dialog.getByRole('alert')).toContainText('This account is disabled.');
    await blocked.close();

    // Role changes land in the select.
    const adminRole = page.getByRole('combobox', { name: `role for ${victim.username}` });
    await adminRole.click();
    await page.getByRole('option', { name: 'admin', exact: true }).click();
    await expect(adminRole).toContainText('admin', { timeout: TIMEOUTS.ui });

    // Deleting the room from the admin list removes it. Other tests own rooms
    // in the same room list, so target this room's row.
    await page
        .locator('li.admin-rooms-row', { hasText: roomId })
        .getByRole('button', { name: 'Delete', exact: true })
        .click();
    const confirm = page.getByRole('dialog', { name: /Delete room/ });
    await confirm.getByRole('textbox', { name: 'confirm slug' }).fill(roomId);
    await confirm.getByRole('button', { name: 'Delete room' }).click();
    await expect(page.getByText(new RegExp(`^${roomId}`))).toHaveCount(0, {
        timeout: TIMEOUTS.ui,
    });

    await victimContext.close();
});

test('a non-admin account cannot reach the admin tables', async ({ page }) => {
    await registerViaApi(page.context(), uniqueTag('plain'));
    await page.goto('/admin');
    await expect(page).toHaveURL(/\/login\?redirect=(%2F|\/)admin/);
    await expect(page.getByRole('heading', { name: 'Users' })).toHaveCount(0);
});

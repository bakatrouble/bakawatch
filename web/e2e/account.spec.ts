import { expect, test } from '@playwright/test';
import { MEDIA, NEW_PASSWORD, PASSWORD, TIMEOUTS } from './support/config';
import {
    addMedia,
    expectReady,
    expectViewerCount,
    joinRoom,
    loginViaUi,
    openAccountDialog,
    openDeleteRoomDialog,
    registerViaApi,
    uniqueTag,
} from './support/helpers';

test('the account display name persists across a reload', async ({ page }) => {
    await registerViaApi(page.context());
    const displayName = uniqueTag('watcher');
    const dialog = await openAccountDialog(page);
    await dialog.getByRole('textbox', { name: 'Display name' }).fill(displayName);
    await dialog.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(dialog.getByText('Display name saved.')).toBeVisible({ timeout: TIMEOUTS.ui });

    await page.reload();
    const again = await openAccountDialog(page);
    await expect(again.getByRole('textbox', { name: 'Display name' })).toHaveValue(displayName, {
        timeout: TIMEOUTS.ui,
    });
});

test('the password can be changed and used for the next login', async ({ page, browser }) => {
    const user = await registerViaApi(page.context());
    const dialog = await openAccountDialog(page);
    await dialog.getByRole('textbox', { name: 'Current password' }).fill(PASSWORD);
    await dialog.getByRole('textbox', { name: /^New password/ }).fill(NEW_PASSWORD);
    await dialog.getByRole('textbox', { name: 'Confirm new password' }).fill(NEW_PASSWORD);
    await dialog.getByRole('button', { name: 'Change password' }).click();
    await expect(dialog.getByText('Password changed.')).toBeVisible({ timeout: TIMEOUTS.ui });

    const fresh = await browser.newContext();
    const freshPage = await fresh.newPage();
    await loginViaUi(freshPage, user.username, NEW_PASSWORD);
    await expect(freshPage.getByRole('button', { name: 'Log in' })).toHaveCount(0);
    await fresh.close();
});

test('account deletion is refused while the account still owns rooms', async ({ page }) => {
    const user = await registerViaApi(page.context());
    const slug = uniqueTag('owned');
    await page.goto('/');
    await page.getByRole('textbox', { name: 'custom slug' }).fill(slug);
    await page.getByRole('button', { name: 'Create', exact: true }).click();
    await expect(page).toHaveURL(new RegExp(`/room/${slug}$`), { timeout: TIMEOUTS.ui });

    const dialog = await openAccountDialog(page);
    await dialog.getByRole('button', { name: 'Delete account' }).click();
    const confirm = page.getByRole('dialog', { name: 'Delete account' });
    await confirm.getByRole('textbox', { name: 'Username' }).fill(user.username);
    await confirm.getByRole('textbox', { name: 'Current password' }).fill(PASSWORD);
    await confirm.getByRole('button', { name: 'Delete account' }).click();

    await expect(confirm.getByText(/Delete or transfer your rooms first/)).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await expect(confirm).toContainText(slug);

    // Delete the room, then the account: the deletion goes through.
    await confirm.getByRole('button', { name: 'Cancel' }).click();
    // The confirm dialog's name also matches /account/, so wait for its close
    // animation to finish before the Account dialog's Close is unambiguous.
    await expect(confirm).toBeHidden({ timeout: TIMEOUTS.ui });
    await dialog.getByRole('button', { name: 'Close' }).click();
    // /account is an entry point only: return to the room to delete it.
    await page.goto(`/room/${slug}`);
    const deleteRoom = await openDeleteRoomDialog(page);
    await deleteRoom.getByRole('textbox', { name: 'confirm slug' }).fill(slug);
    await deleteRoom.getByRole('button', { name: 'Delete room' }).click();
    await expect(page).toHaveURL(/\/$/, { timeout: TIMEOUTS.ui });

    const after = await openAccountDialog(page);
    await after.getByRole('button', { name: 'Delete account' }).click();
    const finalConfirm = page.getByRole('dialog', { name: 'Delete account' });
    await finalConfirm.getByRole('textbox', { name: 'Username' }).fill(user.username);
    await finalConfirm.getByRole('textbox', { name: 'Current password' }).fill(PASSWORD);
    await finalConfirm.getByRole('button', { name: 'Delete account' }).click();
    await expect(page.getByRole('dialog', { name: 'Delete account' })).toHaveCount(0, {
        timeout: TIMEOUTS.ui,
    });
    await expect(page.getByRole('button', { name: 'Log in' })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
});

test('switching rooms from my rooms joins the new room', async ({ page, browser }) => {
    const user = await registerViaApi(page.context());
    const target = uniqueTag('switchtarget');
    const start = uniqueTag('switchstart');
    // The target is created first, so the page ends up on `start`; the switch
    // then goes to `target`, a room this page never joined.
    for (const slug of [target, start]) {
        await page.goto('/');
        await page.getByRole('textbox', { name: 'custom slug' }).fill(slug);
        await page.getByRole('button', { name: 'Create', exact: true }).click();
        await expect(page).toHaveURL(new RegExp(`/room/${slug}$`), { timeout: TIMEOUTS.ui });
    }

    await page.getByRole('button', { name: user.username, exact: true }).click();
    await page.getByRole('menuitem', { name: 'My rooms' }).click();
    await page
        .getByRole('dialog', { name: 'My rooms' })
        .getByRole('link', { name: new RegExp(target) })
        .click();
    await expect(page).toHaveURL(new RegExp(`/room/${target}$`), { timeout: TIMEOUTS.ui });

    // A viewer joining the target room is counted on this page only if the
    // page's socket moved to it.
    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, target);
    await expectViewerCount(page, 2);
    await viewer.close();
});

test('the my-rooms dialog lists owned rooms with their viewer count', async ({ page, browser }) => {
    const user = await registerViaApi(page.context());
    const slug = uniqueTag('myroom');
    await page.goto('/');
    await page.getByRole('textbox', { name: 'custom slug' }).fill(slug);
    await page.getByRole('button', { name: 'Create', exact: true }).click();
    await expect(page).toHaveURL(new RegExp(`/room/${slug}$`), { timeout: TIMEOUTS.ui });
    // Presence (and so the registry's viewer count) reports from the player.
    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);

    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, slug);

    // The dialog reads the room registry once on open, so let the join land.
    await expectViewerCount(viewerPage, 2);
    // My rooms lives in the account dropdown, which the username button opens.
    await page.getByRole('button', { name: user.username, exact: true }).click();
    await page.getByRole('menuitem', { name: 'My rooms' }).click();
    const dialog = page.getByRole('dialog', { name: 'My rooms' });
    await expect(dialog.getByText(slug)).toBeVisible({ timeout: TIMEOUTS.ui });
    // The registry's viewer count catches up with the join.
    await expect
        .poll(() => dialog.getByLabel('2 viewers').count(), { timeout: TIMEOUTS.ui })
        .toBe(1);

    await viewer.close();
});

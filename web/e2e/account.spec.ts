import {
    type Browser,
    type BrowserContext,
    type Locator,
    type Page,
    expect,
    test,
} from '@playwright/test';

import { MEDIA, NEW_PASSWORD, PASSWORD, TIMEOUTS } from './support/config';
import {
    type Credentials,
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

async function fillPasswordChange(dialog: Locator): Promise<void> {
    await dialog.getByTestId('account-password-current').fill(PASSWORD);
    await dialog.getByTestId('account-password-new').fill(NEW_PASSWORD);
    await dialog.getByTestId('account-password-confirm').fill(NEW_PASSWORD);
}

async function submitPasswordChange(page: Page, dialog: Locator): Promise<void> {
    await fillPasswordChange(dialog);
    const changed = page.waitForResponse(
        (res) => res.url().includes('/api/account/password') && res.ok(),
    );
    await dialog.getByTestId('account-password-submit').click();
    await changed;
}

async function openRoomAsGuest(page: Page, slug: string): Promise<void> {
    await page.goto('/');
    await page.getByTestId('landing-room-input').fill(slug);
    await page.getByTestId('landing-go-button').click();
    await expect(page).toHaveURL(new RegExp(`/room/${slug}$`), { timeout: TIMEOUTS.ui });
}

async function openDeleteConfirm(page: Page, username: string): Promise<Locator> {
    const dialog = await openAccountDialog(page);
    await dialog.getByTestId('account-delete-open').click();
    const confirm = page.getByTestId('account-delete-dialog');
    await confirm.getByTestId('account-delete-username').fill(username);
    await confirm.getByTestId('account-delete-password').fill(PASSWORD);
    await confirm.getByTestId('account-delete-confirm').click();
    return confirm;
}

async function expectDeletionRefused(page: Page, user: Credentials): Promise<void> {
    const confirm = await openDeleteConfirm(page, user.username);
    // The refusal is only shown as the server's message: wait for it, since
    // nothing else on the dialog changes when the deletion is refused.
    // oxlint-disable-next-line e2e/no-content-assertions -- server-defined refusal message
    await expect(confirm.getByTestId('account-delete-error')).toContainText(
        'Delete or transfer your rooms first',
        { timeout: TIMEOUTS.ui },
    );

    // Delete the room, then the account: the deletion goes through.
    await confirm.getByTestId('account-delete-cancel').click();
    // Wait for the confirm dialog's close animation before closing the Account dialog.
    await expect(confirm).toBeHidden({ timeout: TIMEOUTS.ui });
}

async function deleteOwnedRoom(page: Page, slug: string): Promise<void> {
    await page.getByTestId('account-dialog').getByTestId('dialog-close').click();
    // /account is an entry point only: return to the room to delete it.
    await page.goto(`/room/${slug}`);
    const deleteRoom = await openDeleteRoomDialog(page);
    await deleteRoom.getByTestId('room-delete-slug').fill(slug);
    await deleteRoom.getByTestId('room-delete-confirm').click();
    await expect(page).toHaveURL(/\/$/, { timeout: TIMEOUTS.ui });
}

async function deleteAccount(page: Page, username: string): Promise<void> {
    const confirm = await openDeleteConfirm(page, username);
    await expect(confirm).toHaveCount(0, { timeout: TIMEOUTS.ui });
    await expect(page.getByTestId('header-login-button')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
}

async function switchToOwnedRoom(page: Page, target: string): Promise<void> {
    await page.getByTestId('account-menu-trigger').click();
    await page.getByTestId('account-menu-my-rooms').click();
    await page.getByTestId('my-rooms-dialog').getByTestId(`my-room-link-${target}`).click();
    await expect(page).toHaveURL(new RegExp(`/room/${target}$`), { timeout: TIMEOUTS.ui });
}

async function openMyRooms(page: Page): Promise<Locator> {
    await page.getByTestId('account-menu-trigger').click();
    await page.getByTestId('account-menu-my-rooms').click();
    return page.getByTestId('my-rooms-dialog');
}

async function joinAsViewer(browser: Browser, roomId: string): Promise<BrowserContext> {
    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);
    return viewer;
}

async function addViewerAndWait(browser: Browser, roomId: string): Promise<BrowserContext> {
    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);
    await expectViewerCount(viewerPage, 2);
    return viewer;
}

test('the account display name persists across a reload', async ({ page }) => {
    await registerViaApi(page.context());
    const displayName = uniqueTag('watcher');
    const dialog = await openAccountDialog(page);
    const saved = page.waitForResponse(
        (res) => res.url().includes('/api/account/display-name') && res.ok(),
    );
    await dialog.getByTestId('account-display-name').fill(displayName);
    await dialog.getByTestId('account-save-name').click();
    await saved;

    await page.reload();
    const again = await openAccountDialog(page);
    await expect(again.getByTestId('account-display-name')).toHaveValue(displayName, {
        timeout: TIMEOUTS.ui,
    });
});

test('the password can be changed and used for the next login', async ({ page, browser }) => {
    const user = await registerViaApi(page.context());
    const dialog = await openAccountDialog(page);
    await submitPasswordChange(page, dialog);

    const fresh = await browser.newContext();
    const freshPage = await fresh.newPage();
    await loginViaUi(freshPage, user.username, NEW_PASSWORD);
    await expect(freshPage.getByTestId('header-login-button')).toHaveCount(0);
    await fresh.close();
});

test('account deletion is refused while the account still owns rooms', async ({ page }) => {
    const user = await registerViaApi(page.context());
    const slug = uniqueTag('owned');
    await openRoomAsGuest(page, slug);

    await expectDeletionRefused(page, user);
    await deleteOwnedRoom(page, slug);
    await deleteAccount(page, user.username);
});

test('switching rooms from my rooms joins the new room', async ({ page, browser }) => {
    await registerViaApi(page.context());
    const target = uniqueTag('switchtarget');
    const start = uniqueTag('switchstart');
    // The target is created first, so the page ends up on `start`; the switch
    // then goes to `target`, a room this page never joined.
    for (const slug of [target, start]) {
        await openRoomAsGuest(page, slug);
    }

    await switchToOwnedRoom(page, target);

    // A viewer joining the target room is counted on this page only if the
    // page's socket moved to it.
    const viewer = await joinAsViewer(browser, target);
    await expectViewerCount(page, 2);
    await viewer.close();
});

test('the my-rooms dialog lists owned rooms with their viewer count', async ({ page, browser }) => {
    await registerViaApi(page.context());
    const slug = uniqueTag('myroom');
    await openRoomAsGuest(page, slug);
    // Presence (and so the registry's viewer count) reports from the player.
    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);

    // The dialog reads the room registry once on open, so let the join land.
    const viewer = await addViewerAndWait(browser, slug);
    // My rooms lives in the account dropdown, which the username button opens.
    const dialog = await openMyRooms(page);
    await expect(dialog.getByTestId(`my-room-link-${slug}`)).toBeVisible({ timeout: TIMEOUTS.ui });
    // The registry's viewer count catches up with the join.
    await expect(dialog.getByTestId(`my-room-viewers-${slug}`)).toHaveAttribute(
        'aria-label',
        '2 viewers',
        { timeout: TIMEOUTS.ui },
    );

    await viewer.close();
});

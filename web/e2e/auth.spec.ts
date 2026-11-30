import { expect, test } from '@playwright/test';
import { PASSWORD, TIMEOUTS } from './support/config';
import {
    authDialog,
    loginViaUi,
    openAccountDialog,
    openRegisterModal,
    registerViaApi,
    registerViaUi,
    uniqueTag,
} from './support/helpers';

test('registering leaves the new account logged in', async ({ page }) => {
    const username = uniqueTag('newbie');
    await registerViaUi(page, username, PASSWORD);

    // The landing form takes a room name for logged-in users too.
    await expect(page).toHaveURL(/\/$/);
    await expect(page.getByTestId('landing-room-input')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
});

test('a password below the server minimum is refused by the form', async ({ page }) => {
    // The form takes its minimum from GET /api/auth/policy (12 here).
    await openRegisterModal(page);
    const dialog = authDialog(page);
    await dialog.getByTestId('auth-username-input').fill(uniqueTag('shortpw'));
    await dialog.getByTestId('auth-password-input').fill('too-short');
    await dialog.getByTestId('auth-submit').click();

    // The registration does not go through: the dialog stays open with its error.
    await expect(dialog.getByRole('alert')).toBeVisible({ timeout: TIMEOUTS.ui });
});

test('a duplicate username shows an error', async ({ page }) => {
    const username = uniqueTag('twin');
    await registerViaUi(page, username, PASSWORD);

    // The first registration leaves its account logged in; log out to register again.
    await page.goto('/');
    const account = await openAccountDialog(page);
    await account.getByTestId('account-logout').click();
    await expect(page.getByTestId('account-dialog')).toBeHidden();

    await openRegisterModal(page);
    const second = authDialog(page);
    await second.getByTestId('auth-username-input').fill(username);
    await second.getByTestId('auth-password-input').fill(PASSWORD);
    await second.getByTestId('auth-submit').click();

    // The second registration is refused: the dialog stays open with its error.
    await expect(second.getByRole('alert')).toBeVisible({ timeout: TIMEOUTS.ui });
});

test('a wrong password is refused and a correct one returns to the guarded page', async ({
    page,
}) => {
    const user = await registerViaApi(page.context());
    // registerViaApi leaves this context logged in, so log out first.
    await page.goto('/');
    const account = await openAccountDialog(page);
    await account.getByTestId('account-logout').click();
    await expect(page.getByTestId('account-dialog')).toBeHidden();

    await page.getByTestId('header-login-button').click();
    const dialog = authDialog(page);
    await dialog.getByTestId('auth-username-input').fill(user.username);
    await dialog.getByTestId('auth-password-input').fill('definitely-wrong');
    await dialog.getByTestId('auth-submit').click();
    // The login is refused: the dialog stays open with its error.
    await expect(dialog.getByRole('alert')).toBeVisible({ timeout: TIMEOUTS.ui });

    // A guarded visit remembers /account; the login then opens the account dialog.
    await loginViaUi(page, user.username, user.password, { guardedPath: '/account' });
    await expect(page.getByTestId('account-dialog')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
});

test('the session survives a reload and logout returns to the logged-out state', async ({
    page,
}) => {
    await registerViaApi(page.context());
    await page.goto('/');
    await expect(page.getByTestId('landing-room-input')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });

    await page.reload();
    await expect(page.getByTestId('landing-room-input')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });

    const account = await openAccountDialog(page);
    await account.getByTestId('account-logout').click();
    await expect(page).toHaveURL(/\/$/);
    await expect(page.getByTestId('header-login-button')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await expect(page.getByTestId('landing-go-button')).toBeVisible();

    // The identity is gone from the server too, not just from this page.
    await page.goto('/');
    await expect(page.getByTestId('header-login-button')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
});

test('guarded routes send logged-out visitors home with the login modal open', async ({ page }) => {
    for (const path of ['/account', '/admin']) {
        await page.goto(path);
        await expect(page).toHaveURL(/\/$/);
        await expect(page.getByRole('dialog')).toBeVisible({
            timeout: TIMEOUTS.ui,
        });
    }
});

test('a non-admin is refused the admin page', async ({ page }) => {
    await registerViaApi(page.context());
    await page.goto('/admin');

    // The router guard sends a logged-in non-admin home, without the login modal.
    await expect(page).toHaveURL(/\/$/);
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await expect(page.getByTestId('admin-heading')).toHaveCount(0);
});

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

    // The landing page only shows the custom-slug form to logged-in users.
    await expect(page).toHaveURL(/\/$/);
    await expect(page.getByRole('textbox', { name: 'custom slug' })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
});

test('a password below the server minimum is rejected in the form', async ({ page }) => {
    // The form takes its minimum from GET /api/auth/policy (12 here).
    await openRegisterModal(page);
    const dialog = authDialog(page);
    await dialog.getByRole('textbox', { name: /^Username/ }).fill(uniqueTag('shortpw'));
    await dialog.getByRole('textbox', { name: /^Password \(min/ }).fill('too-short');
    await dialog.getByRole('button', { name: 'Register', exact: true }).click();

    await expect(dialog.getByText('Password needs 12+ characters.')).toBeVisible();
});

test('a duplicate username shows an error', async ({ page }) => {
    const username = uniqueTag('twin');
    await registerViaUi(page, username, PASSWORD);

    // The first registration leaves its account logged in; log out to register again.
    await page.goto('/');
    const account = await openAccountDialog(page);
    await account.getByRole('button', { name: 'Log out' }).click();
    await expect(page.getByRole('dialog', { name: 'Account' })).toBeHidden();

    await openRegisterModal(page);
    const second = authDialog(page);
    await second.getByRole('textbox', { name: /^Username/ }).fill(username);
    await second.getByRole('textbox', { name: /^Password \(min/ }).fill(PASSWORD);
    await second.getByRole('button', { name: 'Register', exact: true }).click();

    await expect(second.getByText('That username is already taken.')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
});

test('a wrong password is refused and a correct one returns to the guarded page', async ({
    page,
}) => {
    const user = await registerViaApi(page.context());
    // registerViaApi leaves this context logged in, so log out first.
    await page.goto('/');
    const account = await openAccountDialog(page);
    await account.getByRole('button', { name: 'Log out' }).click();
    await expect(page.getByRole('dialog', { name: 'Account' })).toBeHidden();

    await page
        .getByRole('navigation', { name: 'account' })
        .getByRole('button', { name: 'Log in', exact: true })
        .click();
    const dialog = authDialog(page);
    await dialog.getByRole('textbox', { name: 'Username' }).fill(user.username);
    await dialog.getByRole('textbox', { name: 'Password' }).fill('definitely-wrong');
    await dialog.getByRole('button', { name: 'Log in', exact: true }).click();
    await expect(dialog.getByRole('alert')).toContainText('Wrong username or password.');

    // A guarded visit remembers /account; the login then opens the account dialog.
    await loginViaUi(page, user.username, user.password, { guardedPath: '/account' });
    await expect(page.getByRole('dialog', { name: 'Account' })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
});

test('the session survives a reload and logout returns to the logged-out state', async ({
    page,
}) => {
    await registerViaApi(page.context());
    await page.goto('/');
    await expect(page.getByRole('textbox', { name: 'custom slug' })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });

    await page.reload();
    await expect(page.getByRole('textbox', { name: 'custom slug' })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });

    const account = await openAccountDialog(page);
    await account.getByRole('button', { name: 'Log out' }).click();
    await expect(page).toHaveURL(/\/$/);
    await expect(page.getByRole('button', { name: 'Log in' })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await expect(page.getByRole('textbox', { name: 'custom slug' })).toHaveCount(0);

    // The identity is gone from the server too, not just from this page.
    await page.goto('/');
    await expect(page.getByRole('button', { name: 'Log in' })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
});

test('guarded routes send logged-out visitors home with the login modal open', async ({ page }) => {
    for (const path of ['/account', '/admin']) {
        await page.goto(path);
        await expect(page).toHaveURL(/\/$/);
        await expect(page.getByRole('dialog', { name: 'Log in' })).toBeVisible({
            timeout: TIMEOUTS.ui,
        });
    }
});

test('a non-admin is refused the admin page', async ({ page }) => {
    await registerViaApi(page.context());
    await page.goto('/admin');

    // The router guard sends a logged-in non-admin home, without the login modal.
    await expect(page).toHaveURL(/\/$/);
    await expect(page.getByRole('dialog', { name: 'Log in' })).toHaveCount(0);
    await expect(page.getByRole('heading', { name: 'Admin' })).toHaveCount(0);
});

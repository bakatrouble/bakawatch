// The Settings dialog: reachable for anonymous visitors (gear) and logged-in
// users (account menu); the mobile room layout choice is stored and kept
// across reloads. Phone viewport 390x844 for the layout choice.
import { expect, type Page, test } from '@playwright/test';
import { TIMEOUTS } from './support/config';
import { enterRandomRoom, MOBILE_LAYOUT_KEY, registerViaApi } from './support/helpers';

function settingsDialog(page: Page) {
    return page.getByTestId('settings-dialog');
}

test('the anonymous gear opens Settings on the landing page and in a room', async ({ page }) => {
    await page.goto('/');
    await page.getByTestId('account-preferences').click();
    await expect(settingsDialog(page)).toBeVisible({ timeout: TIMEOUTS.ui });
    await settingsDialog(page).getByTestId('settings-done').click();
    await expect(settingsDialog(page)).toBeHidden();

    await enterRandomRoom(page);
    await page.getByTestId('account-preferences').click();
    await expect(settingsDialog(page)).toBeVisible({ timeout: TIMEOUTS.ui });
});

test('a logged-in user reaches Settings from the account menu', async ({ page }) => {
    await registerViaApi(page.context());
    await enterRandomRoom(page);
    // Logged in, the gear is replaced by the account menu.
    await expect(page.getByTestId('account-preferences')).toHaveCount(0);
    await page.getByTestId('account-menu-trigger').click();
    await page.getByTestId('account-menu-ui-settings').click();
    await expect(settingsDialog(page)).toBeVisible({ timeout: TIMEOUTS.ui });
});

test.describe('mobile room layout', () => {
    test.use({ viewport: { width: 390, height: 844 } });

    async function chooseLayout(page: Page, layout: 'sheet' | 'panel'): Promise<void> {
        await page.getByTestId('account-preferences').click();
        const dialog = settingsDialog(page);
        await expect(dialog).toBeVisible({ timeout: TIMEOUTS.ui });
        await dialog.getByTestId(`settings-layout-${layout}-option`).click();
        await expect(dialog.getByTestId(`settings-layout-${layout}-option`)).toHaveAttribute(
            'aria-pressed',
            'true',
        );
        await dialog.getByTestId('settings-done').click();
        await expect(dialog).toBeHidden();
    }

    /** Opens Settings and checks which layout is the chosen one. */
    async function expectLayoutChosen(page: Page, layout: 'sheet' | 'panel'): Promise<void> {
        await page.getByTestId('account-preferences').click();
        const dialog = settingsDialog(page);
        await expect(dialog).toBeVisible({ timeout: TIMEOUTS.ui });
        await expect(dialog.getByTestId(`settings-layout-${layout}-option`)).toHaveAttribute(
            'aria-pressed',
            'true',
        );
        await dialog.getByTestId('settings-done').click();
        await expect(dialog).toBeHidden();
    }

    test('the layout choice is stored and kept across reloads', async ({ page }) => {
        await enterRandomRoom(page);
        // Default: bottom sheet.
        await expectLayoutChosen(page, 'sheet');

        await chooseLayout(page, 'panel');
        expect(await page.evaluate((key) => localStorage.getItem(key), MOBILE_LAYOUT_KEY)).toBe(
            'panel',
        );
        await page.reload();
        await expectLayoutChosen(page, 'panel');

        await chooseLayout(page, 'sheet');
        expect(await page.evaluate((key) => localStorage.getItem(key), MOBILE_LAYOUT_KEY)).toBe(
            'sheet',
        );
        await page.reload();
        await expectLayoutChosen(page, 'sheet');
    });
});

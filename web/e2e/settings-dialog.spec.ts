// The Settings dialog: reachable for anonymous visitors (gear) and logged-in
// users (account menu); the mobile room layout toggle applies at once and
// persists across reloads. Phone viewport 390x844 for the toggle.
import { expect, type Page, test } from '@playwright/test';
import { TIMEOUTS } from './support/config';
import { enterRandomRoom, MOBILE_LAYOUT_KEY, registerViaApi } from './support/helpers';

function settingsDialog(page: Page) {
    return page.getByRole('dialog', { name: 'Settings', exact: true });
}

test('the anonymous gear opens Settings on the landing page and in a room', async ({ page }) => {
    await page.goto('/');
    await page.getByRole('button', { name: 'Preferences', exact: true }).click();
    await expect(settingsDialog(page)).toBeVisible({ timeout: TIMEOUTS.ui });
    await settingsDialog(page).getByRole('button', { name: 'Done', exact: true }).click();
    await expect(settingsDialog(page)).toBeHidden();

    await enterRandomRoom(page);
    await page.getByRole('button', { name: 'Preferences', exact: true }).click();
    await expect(settingsDialog(page)).toBeVisible({ timeout: TIMEOUTS.ui });
});

test('a logged-in user reaches Settings from the account menu', async ({ page }) => {
    const user = await registerViaApi(page.context());
    await enterRandomRoom(page);
    // Logged in, the gear is replaced by the account menu.
    await expect(page.getByRole('button', { name: 'Preferences', exact: true })).toHaveCount(0);
    await page.getByRole('button', { name: user.username, exact: true }).click();
    await page.getByRole('menuitem', { name: 'Settings', exact: true }).click();
    await expect(settingsDialog(page)).toBeVisible({ timeout: TIMEOUTS.ui });
});

test.describe('mobile room layout', () => {
    test.use({ viewport: { width: 390, height: 844 } });

    async function chooseLayout(page: Page, label: 'Bottom sheet' | 'Side panel'): Promise<void> {
        await page.getByRole('button', { name: 'Preferences', exact: true }).click();
        const dialog = settingsDialog(page);
        await expect(dialog).toBeVisible({ timeout: TIMEOUTS.ui });
        await dialog.getByRole('button', { name: label, exact: true }).click();
        await expect(dialog.getByRole('button', { name: label, exact: true })).toHaveAttribute(
            'aria-pressed',
            'true',
        );
        await dialog.getByRole('button', { name: 'Done', exact: true }).click();
        await expect(dialog).toBeHidden();
    }

    test('the toggle applies at once and persists across reloads', async ({ page }) => {
        await enterRandomRoom(page);
        // Default: bottom sheet.
        await expect(page.locator('.room-layout')).toHaveClass(/room-layout-sheet/);

        await chooseLayout(page, 'Side panel');
        await expect(page.locator('.room-layout')).not.toHaveClass(/room-layout-sheet/);
        expect(await page.evaluate((key) => localStorage.getItem(key), MOBILE_LAYOUT_KEY)).toBe(
            'panel',
        );
        // The side panel pushes the stage when the sidebar is shown.
        await page.getByRole('button', { name: 'Show panel' }).click();
        await expect
            .poll(
                () => page.locator('.room-track').evaluate((el) => getComputedStyle(el).transform),
                { timeout: TIMEOUTS.ui },
            )
            .not.toBe('none');

        await page.reload();
        await expect(page.locator('.room-layout')).not.toHaveClass(/room-layout-sheet/);

        await chooseLayout(page, 'Bottom sheet');
        await expect(page.locator('.room-layout')).toHaveClass(/room-layout-sheet/);
        expect(await page.evaluate((key) => localStorage.getItem(key), MOBILE_LAYOUT_KEY)).toBe(
            'sheet',
        );
        await page.reload();
        await expect(page.locator('.room-layout')).toHaveClass(/room-layout-sheet/);
    });
});

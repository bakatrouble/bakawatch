import { expect, test } from '@playwright/test';
import { TIMEOUTS } from './support/config';
import {
    chooseSelectOption,
    joinRoom,
    openRoomSettings,
    registerViaApi,
    uniqueTag,
} from './support/helpers';

/** Create a permanent room from the landing page's custom-slug form. */
async function createSlugRoom(page: Parameters<typeof joinRoom>[0], slug: string): Promise<void> {
    await page.goto('/');
    await page.getByRole('textbox', { name: 'custom slug' }).fill(slug);
    await page.getByRole('button', { name: 'Create', exact: true }).click();
    await expect(page).toHaveURL(new RegExp(`/room/${slug}$`), { timeout: TIMEOUTS.ui });
}

test('a logged-in user creates a custom-slug room and gets slug errors', async ({ page }) => {
    await registerViaApi(page.context());
    await page.goto('/');
    await expect(page.getByRole('textbox', { name: 'custom slug' })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });

    // Invalid characters are refused before any navigation.
    await page.getByRole('textbox', { name: 'custom slug' }).fill('Bad Slug!');
    await page.getByRole('button', { name: 'Create', exact: true }).click();
    await expect(page.getByText('Only a–z, 0–9, - and _.')).toBeVisible();
    await expect(page).toHaveURL(/\/$/);

    const slug = uniqueTag('custom');
    await createSlugRoom(page, slug);
    await expect(page.getByRole('heading', { name: new RegExp(`Room ${slug}`) })).toBeVisible();
});

test('an existing slug joins that room instead of creating a duplicate', async ({
    page,
    browser,
}) => {
    const slug = uniqueTag('taken');
    await registerViaApi(page.context());
    await createSlugRoom(page, slug);

    // A second account asking for the same slug lands in the same room: the
    // server treats an existing slug as a join, not as a creation conflict.
    const other = await browser.newContext();
    const otherPage = await other.newPage();
    await registerViaApi(other);
    await otherPage.goto('/');
    await otherPage.getByRole('textbox', { name: 'custom slug' }).fill(slug);
    await otherPage.getByRole('button', { name: 'Create', exact: true }).click();
    await expect(otherPage).toHaveURL(new RegExp(`/room/${slug}$`), { timeout: TIMEOUTS.ui });
    await expect(otherPage.getByLabel('playlist')).toBeVisible({ timeout: TIMEOUTS.ui });
    // Someone else's room: no delete action for the joiner.
    await expect(otherPage.getByRole('button', { name: 'Delete room' })).toHaveCount(0);

    await other.close();
});

test('a display name change and a slug rename reach the owner', async ({ page, browser }) => {
    const slug = uniqueTag('renamed');
    await registerViaApi(page.context());
    await createSlugRoom(page, slug);

    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, slug);
    await expect(viewerPage.getByRole('heading', { name: `Room ${slug}` })).toBeVisible();

    const settings = await openRoomSettings(page);
    const displayName = uniqueTag('movie-night');
    await settings.getByRole('textbox', { name: 'room display name' }).fill(displayName);
    await settings.getByRole('button', { name: 'Save name' }).click();
    await expect(viewerPage.getByRole('heading', { name: `Room ${displayName}` })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });

    // The slug field is only offered to a signed-in owner.
    const nextSlug = uniqueTag('moved');
    await settings.getByRole('textbox', { name: 'room slug' }).fill(nextSlug);
    await settings.getByRole('button', { name: 'Save slug' }).click();
    await expect(page).toHaveURL(new RegExp(`/room/${nextSlug}$`), { timeout: TIMEOUTS.ui });

    // The default-join-role select is part of the same dialog.
    await chooseSelectOption(page, 'Default join role', 'moderator');
    await expect(settings.getByRole('combobox', { name: 'Default join role' })).toContainText(
        'moderator',
    );

    await viewer.close();
});

// Known bug: a slug rename publishes the snapshot only on the new room id, so
// sockets still joined to the old slug never hear about it. The page that sent
// the rename moves (its REST answer carries the new id); every other client
// stays on the dead slug and its later mutations fail with room_not_found.
test.fixme('a slug rename moves the other clients to the new slug', async ({ page, browser }) => {
    const slug = uniqueTag('rename-both');
    await registerViaApi(page.context());
    await createSlugRoom(page, slug);

    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, slug);

    const settings = await openRoomSettings(page);
    const nextSlug = uniqueTag('both-moved');
    await settings.getByRole('textbox', { name: 'room slug' }).fill(nextSlug);
    await settings.getByRole('button', { name: 'Save slug' }).click();

    await expect(viewerPage).toHaveURL(new RegExp(`/room/${nextSlug}$`), {
        timeout: TIMEOUTS.ui,
    });
    await viewer.close();
});

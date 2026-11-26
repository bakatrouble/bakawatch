import { expect, test } from '@playwright/test';
import { TIMEOUTS } from './support/config';
import {
    chooseSelectOption,
    createRandomRoom,
    expectViewerCount,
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

    // The default-join-role select is on the Security tab of the same dialog.
    await settings.getByRole('tab', { name: 'Security', exact: true }).click();
    await chooseSelectOption(page, 'Default join role', 'moderator');
    await expect(settings.getByRole('combobox', { name: 'Default join role' })).toContainText(
        'moderator',
    );

    await viewer.close();
});

// A slug rename is announced on the old slug's channel, so every other client
// re-joins the new slug and moves its URL.
test('a slug rename moves the other clients to the new slug', async ({ page, browser }) => {
    const slug = uniqueTag('rename-both');
    await registerViaApi(page.context());
    await createSlugRoom(page, slug);

    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, slug);
    // joinRoom returns once the room shell renders, which is before the socket
    // has joined. The rename is sent only to clients already on the old slug,
    // so wait until the viewer's own strip counts both members.
    await expectViewerCount(viewerPage, 2);

    const settings = await openRoomSettings(page);
    const nextSlug = uniqueTag('both-moved');
    await settings.getByRole('textbox', { name: 'room slug' }).fill(nextSlug);
    await settings.getByRole('button', { name: 'Save slug' }).click();

    await expect(viewerPage).toHaveURL(new RegExp(`/room/${nextSlug}$`), {
        timeout: TIMEOUTS.ui,
    });
    await viewer.close();
});

// The settings form is split into tabs. Each tab keeps its own fields, a draft
// typed on one tab survives a switch, and the Danger zone stays on every tab.
test('room settings tabs group the fields and keep the Danger zone visible', async ({ page }) => {
    await createRandomRoom(page);

    const settings = await openRoomSettings(page);
    const general = settings.getByRole('tab', { name: 'General', exact: true });
    const security = settings.getByRole('tab', { name: 'Security', exact: true });
    const playback = settings.getByRole('tab', { name: 'Playback', exact: true });
    await expect(general).toHaveAttribute('aria-selected', 'true');
    await expect(settings.getByRole('textbox', { name: 'room display name' })).toBeVisible();
    await expect(settings.getByRole('combobox', { name: 'Default join role' })).toBeHidden();

    await settings.getByRole('textbox', { name: 'room display name' }).fill('draft name');
    await security.click();
    await expect(settings.getByRole('combobox', { name: 'Default join role' })).toBeVisible();
    await expect(settings.getByRole('textbox', { name: 'room display name' })).toBeHidden();
    await expect(settings.getByRole('button', { name: 'Delete room', exact: true })).toBeVisible();

    await playback.click();
    await expect(settings.getByRole('combobox', { name: 'YouTube player' })).toBeVisible();
    await expect(settings.getByRole('button', { name: 'Delete room', exact: true })).toBeVisible();

    await general.click();
    await expect(settings.getByRole('textbox', { name: 'room display name' })).toHaveValue(
        'draft name',
    );
});

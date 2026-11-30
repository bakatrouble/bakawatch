import {
    type Browser,
    type BrowserContext,
    type Locator,
    type Page,
    expect,
    test,
} from '@playwright/test';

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
async function createSlugRoom(page: Page, slug: string): Promise<void> {
    await page.goto('/');
    await page.getByTestId('landing-room-input').fill(slug);
    await page.getByTestId('landing-go-button').click();
    await expect(page).toHaveURL(new RegExp(`/room/${slug}$`), { timeout: TIMEOUTS.ui });
}

/** Register, open a fresh slug room, and join it from a second browser context. */
async function registerAndOpenSlugRoom(
    page: Page,
    browser: Browser,
    prefix: string,
): Promise<{ viewer: BrowserContext; viewerPage: Page }> {
    const slug = uniqueTag(prefix);
    await registerViaApi(page.context());
    await createSlugRoom(page, slug);

    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, slug);
    return { viewer, viewerPage };
}

async function expectDisplayNameChange(settings: Locator, viewerPage: Page): Promise<void> {
    const displayName = uniqueTag('movie-night');
    await settings.getByTestId('room-settings-display-name-input').fill(displayName);
    await settings.getByTestId('room-settings-save-name').click();
    await expect(viewerPage.getByTestId('room-header-title')).toContainText(displayName, {
        timeout: TIMEOUTS.ui,
    });
}

async function renameSlug(page: Page, settings: Locator, slug: string): Promise<void> {
    await settings.getByTestId('room-settings-slug-input').fill(slug);
    await settings.getByTestId('room-settings-save-slug').click();
    await expect(page).toHaveURL(new RegExp(`/room/${slug}$`), { timeout: TIMEOUTS.ui });
}

async function openSettingsTabs(page: Page): Promise<{
    deleteRoom: Locator;
    displayName: Locator;
    general: Locator;
    joinRole: Locator;
    playback: Locator;
    security: Locator;
    settings: Locator;
}> {
    const settings = await openRoomSettings(page);
    const general = settings.getByTestId('room-settings-tab-general');
    const security = settings.getByTestId('room-settings-tab-security');
    const playback = settings.getByTestId('room-settings-tab-playback');
    const displayName = settings.getByTestId('room-settings-display-name-input');
    const joinRole = settings.getByTestId('room-settings-join-role-select');
    const deleteRoom = settings.getByTestId('room-settings-delete-button');
    return { deleteRoom, displayName, general, joinRole, playback, security, settings };
}

async function expectGeneralTab(
    general: Locator,
    displayName: Locator,
    joinRole: Locator,
): Promise<void> {
    await expect(general).toHaveAttribute('aria-selected', 'true');
    await expect(displayName).toBeVisible();
    await expect(joinRole).toBeHidden();
}

async function expectSecurityTab(
    displayName: Locator,
    joinRole: Locator,
    deleteRoom: Locator,
): Promise<void> {
    await expect(joinRole).toBeVisible();
    await expect(displayName).toBeHidden();
    await expect(deleteRoom).toBeVisible();
}

async function expectPlaybackTab(settings: Locator, deleteRoom: Locator): Promise<void> {
    await expect(settings.getByTestId('room-settings-youtube-select')).toBeVisible();
    await expect(deleteRoom).toBeVisible();
}

test('a logged-in user creates a custom-slug room and gets slug errors', async ({ page }) => {
    await registerViaApi(page.context());
    await page.goto('/');
    await expect(page.getByTestId('landing-room-input')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });

    // Invalid characters are refused: the page stays on the landing page.
    await page.getByTestId('landing-room-input').fill('Bad Slug!');
    await page.getByTestId('landing-go-button').click();
    await expect(page).toHaveURL(/\/$/);

    const slug = uniqueTag('custom');
    await createSlugRoom(page, slug);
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
    await createSlugRoom(otherPage, slug);
    await expect(otherPage.getByTestId('playlist-panel')).toBeVisible({ timeout: TIMEOUTS.ui });
    // Someone else's room: no delete action for the joiner.
    await expect(otherPage.getByTestId('room-settings-delete-button')).toHaveCount(0);

    await other.close();
});

test('a display name change and a slug rename reach the owner', async ({ page, browser }) => {
    const { viewer, viewerPage } = await registerAndOpenSlugRoom(page, browser, 'renamed');

    const settings = await openRoomSettings(page);
    await expectDisplayNameChange(settings, viewerPage);

    // The slug field is only offered to a signed-in owner.
    await renameSlug(page, settings, uniqueTag('moved'));

    // The default-join-role select is on the Security tab of the same dialog.
    await settings.getByTestId('room-settings-tab-security').click();
    await chooseSelectOption(
        page,
        'room-settings-join-role-select',
        'room-settings-join-role-option-cohost',
    );
    // oxlint-disable-next-line e2e/no-content-assertions -- the option label is the chosen value
    await expect(settings.getByTestId('room-settings-join-role-select')).toContainText('Co-host');

    await viewer.close();
});

// A slug rename is announced on the old slug's channel, so every other client
// re-joins the new slug and moves its URL.
test('a slug rename moves the other clients to the new slug', async ({ page, browser }) => {
    const { viewer, viewerPage } = await registerAndOpenSlugRoom(page, browser, 'rename-both');
    // joinRoom returns once the room shell renders, which is before the socket
    // has joined. The rename is sent only to clients already on the old slug,
    // so wait until the viewer's own strip counts both members.
    await expectViewerCount(viewerPage, 2);

    const settings = await openRoomSettings(page);
    const nextSlug = uniqueTag('both-moved');
    await settings.getByTestId('room-settings-slug-input').fill(nextSlug);
    await settings.getByTestId('room-settings-save-slug').click();

    await expect(viewerPage).toHaveURL(new RegExp(`/room/${nextSlug}$`), {
        timeout: TIMEOUTS.ui,
    });
    await viewer.close();
});

// The settings form is split into tabs. Each tab keeps its own fields, a draft
// typed on one tab survives a switch, and the Danger zone stays on every tab.
test('room settings tabs group the fields and keep the Danger zone visible', async ({ page }) => {
    await createRandomRoom(page);

    const { settings, general, security, playback, displayName, joinRole, deleteRoom } =
        await openSettingsTabs(page);
    await expectGeneralTab(general, displayName, joinRole);

    await displayName.fill('draft name');
    await security.click();
    await expectSecurityTab(displayName, joinRole, deleteRoom);

    await playback.click();
    await expectPlaybackTab(settings, deleteRoom);

    await general.click();
    await expect(displayName).toHaveValue('draft name');
});

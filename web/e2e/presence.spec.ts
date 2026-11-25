import { expect, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    chooseSelectOption,
    createRandomRoom,
    expectReady,
    joinRoom,
    openRoomSettings,
} from './support/helpers';

const JOIN_PASSWORD = 'join-me-please';

test('a second context joins the viewer strip and leaving retires the entry', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);

    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);

    const ownerStrip = page.getByRole('region', { name: 'Viewers' });
    await expect(ownerStrip.locator('.room-presence-total')).toHaveAttribute(
        'aria-label',
        '2 viewers',
        { timeout: TIMEOUTS.ui },
    );
    // Exactly one row in each strip is this tab's own entry.
    await expect(ownerStrip.getByLabel('You')).toHaveCount(1);
    await expect(viewerPage.getByRole('region', { name: 'Viewers' }).getByLabel('You')).toHaveCount(
        1,
    );

    // The server drops the closed socket's participant and fans out the
    // batch, so the strip updates without waiting for a staleness window.
    await viewer.close();
    await expect(ownerStrip.locator('.room-presence-total')).toHaveAttribute(
        'aria-label',
        '1 viewers',
        { timeout: TIMEOUTS.ui },
    );
});

test('a viewer joining a room without media is counted and listed by name', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);

    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    await joinRoom(viewerPage, roomId);

    const viewerStrip = viewerPage.getByRole('region', { name: 'Viewers' });
    const ownerStrip = page.getByRole('region', { name: 'Viewers' });
    await expect(ownerStrip.locator('.room-presence-total')).toHaveAttribute(
        'aria-label',
        '2 viewers',
        { timeout: TIMEOUTS.ui },
    );
    // The name this viewer sees on its own row must be the name the owner's
    // strip shows for that viewer: no raw user id in either strip.
    const selfName = (
        await viewerStrip
            .locator('.room-presence-user:has([aria-label="You"]) .room-presence-name')
            .textContent()
    )?.trim();
    expect(selfName).toBeTruthy();
    await expect(
        ownerStrip.locator('.room-presence-name', { hasText: selfName ?? '' }),
    ).toHaveCount(1, { timeout: TIMEOUTS.ui });
    await viewer.close();
});

test('a guest gets no playlist form, settings or delete until the default role changes', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);

    const guest = await browser.newContext();
    const guestPage = await guest.newPage();
    await joinRoom(guestPage, roomId);

    await expect(guestPage.getByRole('textbox', { name: 'media url', exact: true })).toHaveCount(0);
    await expect(guestPage.getByRole('button', { name: 'Room settings' })).toHaveCount(0);
    await expect(guestPage.getByRole('button', { name: 'Delete room' })).toHaveCount(0);

    const settings = await openRoomSettings(page);
    await settings.getByRole('tab', { name: 'Security', exact: true }).click();
    await chooseSelectOption(page, 'Default join role', 'moderator');
    await expect(settings.getByRole('combobox', { name: 'Default join role' })).toContainText(
        'moderator',
    );
    await settings.getByRole('button', { name: 'Done' }).click();

    const moderator = await browser.newContext();
    const moderatorPage = await moderator.newPage();
    await joinRoom(moderatorPage, roomId);
    await expect(
        moderatorPage.getByRole('textbox', { name: 'media url', exact: true }),
    ).toBeVisible({ timeout: TIMEOUTS.ui });
    // A moderator opens settings but the Danger zone (Delete room) is owner/admin only.
    await expect(moderatorPage.getByRole('button', { name: 'Room settings' })).toBeVisible();
    await moderatorPage.getByRole('button', { name: 'Room settings' }).click();
    const modSettings = moderatorPage.getByRole('dialog', { name: 'Room settings' });
    await expect(modSettings).toBeVisible({ timeout: TIMEOUTS.ui });
    await expect(modSettings.getByRole('button', { name: 'Delete room' })).toHaveCount(0);
    await expect(moderatorPage.getByRole('button', { name: 'Delete room' })).toHaveCount(0);
});

test('a join password gates the room until it is cleared', async ({ page, browser }) => {
    const roomId = await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);

    const settings = await openRoomSettings(page);
    await settings.getByRole('tab', { name: 'Security', exact: true }).click();
    await settings.getByRole('textbox', { name: 'new join password' }).fill(JOIN_PASSWORD);
    await settings.getByRole('button', { name: 'Set password' }).click();
    await expect(settings.getByText('Password on')).toBeVisible({ timeout: TIMEOUTS.ui });
    await settings.getByRole('button', { name: 'Done' }).click();

    const visitor = await browser.newContext();
    const visitorPage = await visitor.newPage();
    await visitorPage.goto(`/room/${roomId}`);
    const prompt = visitorPage.getByRole('form', { name: 'room password' });
    await expect(prompt).toBeVisible({ timeout: TIMEOUTS.ui });
    // The prompt is an input in the stage, where the player would be, not a
    // message line above it.
    await expect(visitorPage.locator('.room-stage form[aria-label="room password"]')).toBeVisible();

    await visitorPage.getByPlaceholder('Room password').fill('not-the-password');
    await visitorPage.getByRole('button', { name: 'Join room' }).click();
    await expect(visitorPage.getByText('Wrong password, try again.')).toBeVisible({
        timeout: TIMEOUTS.ui,
    });

    await visitorPage.getByPlaceholder('Room password').fill(JOIN_PASSWORD);
    await visitorPage.getByRole('button', { name: 'Join room' }).click();
    await expect(prompt).toBeHidden({ timeout: TIMEOUTS.ui });
    await expect(
        visitorPage.getByRole('region', { name: 'Viewers' }).locator('.room-presence-total'),
    ).toHaveAttribute('aria-label', '2 viewers', { timeout: TIMEOUTS.ui });

    const reopened = await openRoomSettings(page);
    await reopened.getByRole('tab', { name: 'Security', exact: true }).click();
    await reopened.getByRole('button', { name: 'Clear' }).click();
    await expect(reopened.getByText('No password')).toBeVisible({ timeout: TIMEOUTS.ui });
    await reopened.getByRole('button', { name: 'Done' }).click();

    const later = await browser.newContext();
    const laterPage = await later.newPage();
    await laterPage.goto(`/room/${roomId}`);
    await expect(laterPage.getByRole('region', { name: 'Viewers' })).toBeVisible({
        timeout: TIMEOUTS.ui,
    });
    await expect(laterPage.getByRole('form', { name: 'room password' })).toHaveCount(0);
});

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
// Presence entries are only removed from the strip after the client-side
// staleness window (RoomPresence HIDE_MS = 60 s): the server keeps a
// participant row after its socket disconnects.
const PRESENCE_HIDE_MS = 60_000;

test('a second context joins the viewer strip and leaving retires the entry', async ({
    page,
    browser,
}) => {
    test.setTimeout(PRESENCE_HIDE_MS * 2);
    const roomId = await createRandomRoom(page);
    // The presence reporter reads the player, so a queued item is needed.
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);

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

    await viewer.close();
    // The closed tab stops sending heartbeats; once the entry is older than
    // the staleness window the strip drops it.
    await expect
        .poll(() => ownerStrip.locator('.room-presence-total').getAttribute('aria-label'), {
            timeout: PRESENCE_HIDE_MS + 30_000,
            intervals: [2000],
        })
        .toBe('1 viewers');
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
    await expect(guestPage.getByRole('button', { name: 'Settings' })).toHaveCount(0);
    await expect(guestPage.getByRole('button', { name: 'Delete room' })).toHaveCount(0);

    const settings = await openRoomSettings(page);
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
    await expect(moderatorPage.getByRole('button', { name: 'Settings' })).toBeVisible();
});

test('a join password gates the room until it is cleared', async ({ page, browser }) => {
    const roomId = await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);

    const settings = await openRoomSettings(page);
    await settings.getByRole('textbox', { name: 'new join password' }).fill(JOIN_PASSWORD);
    await settings.getByRole('button', { name: 'Set password' }).click();
    await expect(settings.getByText('Password on')).toBeVisible({ timeout: TIMEOUTS.ui });
    await settings.getByRole('button', { name: 'Done' }).click();

    const visitor = await browser.newContext();
    const visitorPage = await visitor.newPage();
    await visitorPage.goto(`/room/${roomId}`);
    const prompt = visitorPage.getByRole('form', { name: 'room password' });
    await expect(prompt).toBeVisible({ timeout: TIMEOUTS.ui });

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

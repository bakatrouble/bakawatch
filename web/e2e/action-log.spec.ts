// The sidebar's Logs tab shows the action log alone: no "Action log (N)" header
// or Hide/Show toggle, no "N actions" line. An actor name is ellipsized in its
// column, and its full value is the element's title (the hover tooltip).
import { expect, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, expectReady } from './support/helpers';

test('the Logs tab is the bare log: no header, toggle or count line', async ({ page }) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);

    await page.getByRole('button', { name: 'Logs' }).click();
    const log = page.getByLabel('action log', { exact: true });
    await expect(log).toContainText('Media added', { timeout: TIMEOUTS.ui });
    await expect(page.getByRole('button', { name: /Action log/ })).toHaveCount(0);
    await expect(page.getByLabel('action log section')).toHaveCount(0);
    await expect(log.getByText(/\bactions$/)).toHaveCount(0);
});

test('an actor name is ellipsized in its column, with the full name as its title', async ({
    page,
}) => {
    await createRandomRoom(page);
    await addMedia(page, MEDIA.short);
    await expectReady(page, 0);

    await page.getByRole('button', { name: 'Logs' }).click();
    const actor = page
        .getByLabel('action log', { exact: true })
        .locator('.log-list-item .meta-muted')
        .first();
    await expect(actor).toBeVisible({ timeout: TIMEOUTS.ui });
    const style = await actor.evaluate((el) => {
        const computed = getComputedStyle(el);
        return {
            title: el.getAttribute('title') ?? '',
            text: el.textContent?.trim() ?? '',
            overflow: computed.overflowX,
            textOverflow: computed.textOverflow,
            whiteSpace: computed.whiteSpace,
            width: el.getBoundingClientRect().width,
        };
    });
    expect(style.title).toBe(style.text);
    expect(style.title.length).toBeGreaterThan(0);
    expect(style.overflow).toBe('hidden');
    expect(style.textOverflow).toBe('ellipsis');
    expect(style.whiteSpace).toBe('nowrap');
    // max-w-32: 8rem.
    expect(style.width).toBeLessThanOrEqual(128.5);
});

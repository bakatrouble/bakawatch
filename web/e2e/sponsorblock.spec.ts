// SponsorBlock on the room seekbar and in Room settings. The fixture
// clip is not a YouTube item, so the resolver never fetches segments: the room
// socket is relayed and every ready playlist item gets the two segments the
// resolver would have stamped. The room settings, the snapshot, and the skin
// are the real ones. Server-side skips, cancel, and undo are covered by the Rust
// tests (the room clock needs a YouTube item and a SponsorBlock source here).
import { type Locator, type Page, expect, test } from '@playwright/test';

import { MEDIA, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, expectReady, togglePlayback } from './support/helpers';

// A sponsor (skipped by default) at 2-4 s and an intro (only shown) at 6-8 s on the ~15 s clip.
const SEGMENTS = [
    { actionType: 'skip', category: 'sponsor', endMs: 4000, startMs: 2000 },
    { actionType: 'skip', category: 'intro', endMs: 8000, startMs: 6000 },
];

// Adds the segments to each ready item of a server frame, at any depth.
function stampSegments(value: unknown): unknown {
    if (Array.isArray(value)) {
        return value.map(stampSegments);
    }
    if (value === null || typeof value !== 'object') {
        return value;
    }
    const record = value as Record<string, unknown>;
    const copy = stampRecord(record);
    if (typeof record.id === 'string' && record.ingestStatus === 'ready') {
        copy.sponsorSegments = SEGMENTS;
    }
    return copy;
}

function stampRecord(record: Record<string, unknown>): Record<string, unknown> {
    const copy: Record<string, unknown> = {};
    for (const [key, entry] of Object.entries(record)) {
        copy[key] = stampSegments(entry);
    }
    return copy;
}

function relayWithSegments(message: string | Buffer): string | Buffer {
    if (typeof message !== 'string') {
        return message;
    }
    try {
        return JSON.stringify(stampSegments(JSON.parse(message)));
    } catch {
        return message;
    }
}

async function relaySegments(page: Page): Promise<void> {
    await page.routeWebSocket(/\/api\/ws/, (ws) => {
        const server = ws.connectToServer();
        server.onMessage((message) => ws.send(relayWithSegments(message)));
        ws.onMessage((message) => server.send(message));
    });
}

async function readyRoomWithSegments(page: Page): Promise<void> {
    await relaySegments(page);
    await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    // A fresh join snapshot carries the item with its segments.
    await page.reload();
    // The control bar shows once playback starts; the seekbar needs it in the tree.
    await togglePlayback(page);
}

async function chooseCategoryMode(
    settings: Locator,
    category: string,
    mode: 'show' | 'off',
): Promise<void> {
    await settings
        .getByTestId(`sponsorblock-${category}-mode`)
        .getByTestId(`sponsorblock-mode-option-${mode}`)
        .click();
}

async function openSeekbarSettings(page: Page): Promise<{ bars: Locator; settings: Locator }> {
    const seekbar = page.locator('.skin-time-slider-root');
    const bars = seekbar.locator('.skin-time-slider-sponsor');
    await expect(bars).toHaveCount(2);

    // The skin's own cog is also named Settings; the sidebar button is the room one.
    await page.getByTestId('room-sidebar-settings-button').click();
    const settings = page.getByTestId('room-settings-dialog');
    await expect(settings).toBeVisible({ timeout: TIMEOUTS.ui });
    await settings.getByTestId('room-settings-tab-playback').click();
    return { bars, settings };
}

async function expectCategoryModes(settings: Locator, bars: Locator): Promise<void> {
    // Each category is a toggle group now; the option ids repeat per group, so scope them.
    await chooseCategoryMode(settings, 'sponsor', 'show');
    // The sponsor stays drawn as a shown segment; the snapshot answers the PATCH.
    await expect(bars).toHaveCount(2);

    await chooseCategoryMode(settings, 'intro', 'off');
    await expect(bars).toHaveCount(1);
}

async function clickSeekbarAt(page: Page, fraction: number): Promise<void> {
    const seekbar = page.locator('.skin-time-slider-root');
    const box = await seekbar.boundingBox();
    expect(box).not.toBeNull();
    if (box === null) {
        return;
    }
    await page.mouse.click(box.x + box.width * fraction, box.y + box.height / 2);
}

test('turning a category to Show only or Off in Room settings changes the rail at once', async ({
    page,
}) => {
    await readyRoomWithSegments(page);
    // The settings dialog marks the page aria-hidden while it is open, so the
    // rail is out of the accessibility tree: includeHidden keeps the role locator.
    const { bars, settings } = await openSeekbarSettings(page);

    const toggle = settings.getByTestId('room-settings-sponsorblock');
    await expect(toggle).toBeChecked();
    await expectCategoryModes(settings, bars);

    await toggle.click();
    await expect(toggle).not.toBeChecked();
    await expect(bars).toHaveCount(0, { timeout: TIMEOUTS.ui });
});

test('inside a show-only segment a viewer can skip it by hand', async ({ page }) => {
    await readyRoomWithSegments(page);
    const slider = page.getByTestId('skin-seek-slider').getByRole('slider');
    // Click about 6.75 s: inside the intro (6-8 s, shown only).
    await clickSeekbarAt(page, 0.45);

    const skip = page.getByTestId('skin-skip-segment');
    await expect(skip).toBeVisible({ timeout: TIMEOUTS.ui });
    await skip.click();
    // The jump lands on the segment end (8 s).
    await expect
        .poll(async () => Number(await slider.getAttribute('aria-valuenow')), {
            timeout: TIMEOUTS.ui,
        })
        .toBeGreaterThanOrEqual(7.5);
    await expect(skip).toBeHidden();
});

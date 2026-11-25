// SponsorBlock on the room seekbar and in Room settings (SYNC-259). The fixture
// clip is not a YouTube item, so the resolver never fetches segments: the room
// socket is relayed and every ready playlist item gets the two segments the
// resolver would have stamped. The room settings, the snapshot, and the skin
// are the real ones. Server-side skips, cancel, and undo are covered by the Rust
// tests (the room clock needs a YouTube item and a SponsorBlock source here).
import { expect, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import {
    addMedia,
    chooseSelectOption,
    createRandomRoom,
    expectReady,
    togglePlayback,
} from './support/helpers';

// A sponsor (skipped by default) at 2-4 s and an intro (only shown) at 6-8 s on the ~15 s clip.
const SEGMENTS = [
    { startMs: 2000, endMs: 4000, category: 'sponsor', actionType: 'skip' },
    { startMs: 6000, endMs: 8000, category: 'intro', actionType: 'skip' },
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
    const copy: Record<string, unknown> = {};
    for (const [key, entry] of Object.entries(record)) {
        copy[key] = stampSegments(entry);
    }
    if (typeof record.id === 'string' && record.ingestStatus === 'ready') {
        copy.sponsorSegments = SEGMENTS;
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

async function relaySegments(page: import('@playwright/test').Page): Promise<void> {
    await page.routeWebSocket(/\/api\/ws/, (ws) => {
        const server = ws.connectToServer();
        server.onMessage((message) => ws.send(relayWithSegments(message)));
        ws.onMessage((message) => server.send(message));
    });
}

async function readyRoomWithSegments(page: import('@playwright/test').Page): Promise<void> {
    await relaySegments(page);
    await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    // A fresh join snapshot carries the item with its segments.
    await page.reload();
    // The control bar shows once playback starts; the seekbar needs it in the tree.
    await togglePlayback(page);
}

test('the rail draws the room segments in their colors and names the one under the pointer', async ({
    page,
}) => {
    await readyRoomWithSegments(page);
    const slider = page.getByRole('slider', { name: 'Seek' });
    const bars = slider.locator('.skin-time-slider-sponsor');
    // Defaults: the sponsor (skip) and the intro (show only) are both drawn.
    await expect(bars).toHaveCount(2);
    await expect(bars.first()).toHaveCSS('background-color', 'rgb(0, 212, 0)');

    const box = await slider.boundingBox();
    expect(box).not.toBeNull();
    if (box === null) {
        return;
    }
    // About 3 s of a 15 s clip sits inside the sponsor segment.
    await page.mouse.move(box.x + box.width * 0.2, box.y + box.height / 2);
    await expect(slider.locator('.skin-time-slider-preview-label')).toHaveText(
        'Sponsor · 0:02–0:04',
    );
});

test('turning a category to Show only or Off in Room settings changes the rail at once', async ({
    page,
}) => {
    await readyRoomWithSegments(page);
    // The settings dialog marks the page aria-hidden while it is open, so the
    // rail is out of the accessibility tree: includeHidden keeps the role locator.
    const slider = page.getByRole('slider', { name: 'Seek', includeHidden: true });
    const bars = slider.locator('.skin-time-slider-sponsor');
    await expect(bars).toHaveCount(2);

    // The skin's own cog is also named Settings; the sidebar button is the room one.
    await page.getByRole('complementary').getByRole('button', { name: 'Settings' }).click();
    const settings = page.getByRole('dialog', { name: 'Room settings' });
    await expect(settings).toBeVisible({ timeout: TIMEOUTS.ui });
    await settings.getByRole('tab', { name: 'Playback', exact: true }).click();
    const toggle = settings.getByRole('switch', { name: 'SponsorBlock in this room' });
    await expect(toggle).toBeChecked();
    await chooseSelectOption(page, 'Sponsor', 'Show only');
    // The sponsor stays drawn as a shown segment; the snapshot answers the PATCH.
    await expect(bars).toHaveCount(2);

    await chooseSelectOption(page, 'Intro', 'Off');
    await expect(bars).toHaveCount(1);

    await toggle.click();
    await expect(toggle).not.toBeChecked();
    await expect(bars).toHaveCount(0, { timeout: TIMEOUTS.ui });
});

test('inside a show-only segment a viewer can skip it by hand', async ({ page }) => {
    await readyRoomWithSegments(page);
    const slider = page.getByRole('slider', { name: 'Seek' });
    const box = await slider.boundingBox();
    expect(box).not.toBeNull();
    if (box === null) {
        return;
    }
    // Click about 6.75 s: inside the intro (6-8 s, shown only).
    await page.mouse.click(box.x + box.width * 0.45, box.y + box.height / 2);
    const skip = page.getByRole('button', { name: 'Skip segment' });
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

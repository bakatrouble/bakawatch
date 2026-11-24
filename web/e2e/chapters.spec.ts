// YouTube-style chapters on the room seekbar (SYNC-260). The fixture host has no
// chapter metadata, so the room socket is relayed and every ready playlist item
// gets the chapters the resolver would have stamped. Everything else is the real
// server, the real resolve of the local clip and the real skin.
import { expect, test } from '@playwright/test';
import { MEDIA, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, expectReady, togglePlayback } from './support/helpers';

const CHAPTERS = [
    { startMs: 0, endMs: 5000, title: 'Opening' },
    { startMs: 5000, endMs: 10000, title: 'Middle part' },
    { startMs: 10000, endMs: 15000, title: 'Closing' },
];

// Adds the chapters to each ready item of a server frame, at any depth.
function stampChapters(value: unknown): unknown {
    if (Array.isArray(value)) {
        return value.map(stampChapters);
    }
    if (value === null || typeof value !== 'object') {
        return value;
    }
    const record = value as Record<string, unknown>;
    const copy: Record<string, unknown> = {};
    for (const [key, entry] of Object.entries(record)) {
        copy[key] = stampChapters(entry);
    }
    if (typeof record.id === 'string' && record.ingestStatus === 'ready') {
        copy.chapters = CHAPTERS;
    }
    return copy;
}

function relayWithChapters(message: string | Buffer): string | Buffer {
    if (typeof message !== 'string') {
        return message;
    }
    try {
        return JSON.stringify(stampChapters(JSON.parse(message)));
    } catch {
        return message;
    }
}

test('a chaptered item splits the seekbar and names the chapter under the pointer', async ({
    page,
}) => {
    await page.routeWebSocket(/\/api\/ws/, (ws) => {
        const server = ws.connectToServer();
        server.onMessage((message) => ws.send(relayWithChapters(message)));
        ws.onMessage((message) => server.send(message));
    });

    await createRandomRoom(page);
    await addMedia(page, MEDIA.long);
    await expectReady(page, 0);
    // A fresh join snapshot carries the item with its chapters.
    await page.reload();

    // The control bar stays invisible until playback starts; start it so the
    // seekbar is in the accessibility tree and can be hovered.
    await togglePlayback(page);
    const slider = page.getByRole('slider', { name: 'Seek' });
    const segments = slider.locator('.skin-time-slider-segment');
    await expect(segments).toHaveCount(CHAPTERS.length);
    await expect(page.locator('.skin-chapter-title')).toHaveText('Opening');

    // Hovering the middle of the rail (about 7.5 s of a 15 s clip) names that chapter.
    const box = await slider.boundingBox();
    expect(box).not.toBeNull();
    if (box === null) {
        return;
    }
    await page.mouse.move(box.x + box.width * 0.5, box.y + box.height / 2);
    await expect(slider.locator('.skin-time-slider-preview-label')).toContainText('Middle part ·');
    await expect(slider.locator('.skin-time-slider-segment.skin-time-slider-hovered')).toHaveCount(
        1,
    );

    // A click on the rail seeks into the middle chapter; its title is then the
    // current one, and clicking the title jumps back to that chapter's start.
    await page.mouse.click(box.x + box.width * 0.5, box.y + box.height / 2);
    const title = page.locator('.skin-chapter-title');
    await expect(title).toHaveText('Middle part');
    await title.click();
    await expect
        .poll(async () => Number(await slider.getAttribute('aria-valuenow')), {
            timeout: TIMEOUTS.ui,
        })
        .toBeLessThanOrEqual(6);
    await expect(title).toHaveText('Middle part');
});

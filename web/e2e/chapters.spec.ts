// YouTube-style chapters on the room seekbar. The fixture host has no
// chapter metadata, so the room socket is relayed and every ready playlist item
// gets the chapters the resolver would have stamped. Everything else is the real
// server, the real resolve of the local clip and the real skin.
import { type Locator, type Page, expect, test } from '@playwright/test';

import { MEDIA, TIMEOUTS } from './support/config';
import { addMedia, createRandomRoom, expectReady, togglePlayback } from './support/helpers';

interface Box {
    height: number;
    width: number;
    x: number;
    y: number;
}

const CHAPTERS = [
    { endMs: 5000, startMs: 0, title: 'Opening' },
    { endMs: 10_000, startMs: 5000, title: 'Middle part' },
    { endMs: 15_000, startMs: 10_000, title: 'Closing' },
];

// Adds the chapters to each ready item of a server frame, at any depth.
function stampRecord(record: Record<string, unknown>): Record<string, unknown> {
    const copy: Record<string, unknown> = {};
    for (const [key, entry] of Object.entries(record)) {
        copy[key] = stampChapters(entry);
    }
    return copy;
}

function stampChapters(value: unknown): unknown {
    if (Array.isArray(value)) {
        return value.map(stampChapters);
    }
    if (value === null || typeof value !== 'object') {
        return value;
    }
    const record = value as Record<string, unknown>;
    const copy = stampRecord(record);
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

async function openChapterRoom(page: Page): Promise<{ seekbar: Locator; slider: Locator }> {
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
    return {
        seekbar: page.locator('.skin-time-slider-root'),
        slider: page.getByTestId('skin-seek-slider').getByRole('slider'),
    };
}

async function hoverMiddleChapter(page: Page, seekbar: Locator, box: Box): Promise<void> {
    await page.mouse.move(box.x + box.width * 0.5, box.y + box.height / 2);
    await expect(seekbar.locator('.skin-time-slider-preview-label')).toContainText(
        CHAPTERS[1].title,
    );
}

async function clickMiddleChapter(page: Page, slider: Locator, box: Box): Promise<void> {
    await page.mouse.click(box.x + box.width * 0.5, box.y + box.height / 2);
    const title = page.locator('.skin-chapter-title');
    await expect(title).toHaveText(CHAPTERS[1].title);
    await title.click();
    await expect
        .poll(async () => Number(await slider.getAttribute('aria-valuenow')), {
            timeout: TIMEOUTS.ui,
        })
        .toBeLessThanOrEqual(CHAPTERS[1].startMs / 1000 + 1);
    await expect(title).toHaveText(CHAPTERS[1].title);
}

test('hovering the seekbar names the chapter under the pointer, and its title seeks back', async ({
    page,
}) => {
    const { seekbar, slider } = await openChapterRoom(page);
    await expect(page.locator('.skin-chapter-title')).toHaveText(CHAPTERS[0].title);

    // Hovering the middle of the rail (about 7.5 s of a 15 s clip) names that chapter.
    const box = await seekbar.boundingBox();
    expect(box).not.toBeNull();
    if (box === null) {
        return;
    }
    await hoverMiddleChapter(page, seekbar, box);

    // A click on the rail seeks into the middle chapter; its title is then the
    // current one, and clicking the title jumps back to that chapter's start.
    await clickMiddleChapter(page, slider, box);
});

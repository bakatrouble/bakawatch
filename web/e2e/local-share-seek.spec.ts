import { type Page, expect, test } from '@playwright/test';

import { CLIP_FILES, TIMEOUTS } from './support/config';
import {
    createRandomRoom,
    expectPlaying,
    expectReady,
    joinRoom,
    mediaState,
    togglePlayback,
} from './support/helpers';

/** Seek the room player's media element (shadow roots included). */
async function seek(page: Page, seconds: number): Promise<void> {
    await page.evaluate((target) => {
        const find = (root: Document | ShadowRoot | Element): HTMLVideoElement | null => {
            const direct = root.querySelector('video');
            if (direct) {
                return direct;
            }
            for (const element of root.querySelectorAll('*')) {
                if (element.shadowRoot) {
                    const found = find(element.shadowRoot);
                    if (found) {
                        return found;
                    }
                }
            }
            return null;
        };
        const video = find(document);
        if (video) {
            video.currentTime = target;
        }
    }, seconds);
}

const FILES = [
    ['big.webm', CLIP_FILES.big],
    ['tail.mp4 (moov at end)', CLIP_FILES.tail],
] as const;

interface SeekLog {
    log: string[];
    started: Map<string, number>;
}

async function openSharedLocalFile(page: Page, file: string): Promise<string> {
    // Installed before the first navigation: a reload would mint a new
    // anonymous identity and drop the owner's share rights.
    await page.addInitScript(() => {
        Reflect.deleteProperty(window, 'showOpenFilePicker');
    });
    const roomId = await createRandomRoom(page);

    const chooser = page.waitForEvent('filechooser');
    await page.getByTestId('playlist-share-local-file').click();
    await (await chooser).setFiles(file);
    await expectReady(page, 0);
    return roomId;
}

function trackMediaRequests(viewer: Page, { log, started }: SeekLog): void {
    viewer.on('request', (request) => {
        if (request.url().includes('/api/media/local/')) {
            started.set(request.url(), Date.now());
        }
    });
    viewer.on('response', (response) => {
        if (response.url().includes('/api/media/local/')) {
            const headers = response.request().headers();
            const t0 = started.get(response.url()) ?? Date.now();
            log.push(
                `range=${headers.range ?? '-'} status=${response.status()} ` +
                    `content-range=${response.headers()['content-range'] ?? '-'} ` +
                    `ms=${Date.now() - t0}`,
            );
        }
    });
    viewer.on('requestfailed', (request) => {
        if (request.url().includes('/api/media/local/')) {
            log.push(
                `range=${request.headers().range ?? '-'} FAILED ${request.failure()?.errorText}`,
            );
        }
    });
}

async function joinSharedLockedRoom(viewer: Page, roomId: string): Promise<void> {
    await joinRoom(viewer, roomId);
    await expectReady(viewer, 0);
}

interface SeekTarget {
    label: string;
    page: Page;
    target: number;
    viewer: Page;
}

async function seekOnce({ label, page, target, viewer }: SeekTarget): Promise<void> {
    const began = Date.now();
    await seek(page, target);
    await expect
        .poll(async () => Math.abs(((await mediaState(viewer))?.currentTime ?? -99) - target), {
            timeout: TIMEOUTS.playback,
        })
        .toBeLessThan(1);
    const err = await viewer.evaluate(() => document.querySelector('video')?.error?.code ?? null);
    expect(err).toBeNull();
    console.log(
        `[${label}] seek ${target}s: viewer settled in ${Date.now() - began}ms, error=${err}`,
    );
}

async function expectSeeksToFollow(page: Page, viewer: Page, label: string): Promise<void> {
    await togglePlayback(page);
    await expectPlaying(viewer);
    for (const target of [45, 10, 55, 3, 30]) {
        await seekOnce({ label, page, target, viewer });
    }
}

for (const [label, file] of FILES) {
    test(`shared local file ${label}: seeks keep playing on owner and viewer`, async ({
        page,
        browser,
    }) => {
        test.setTimeout(180_000);
        const roomId = await openSharedLocalFile(page, file);
        const viewerContext = await browser.newContext();
        const viewer = await viewerContext.newPage();
        const seekLog: SeekLog = { log: [], started: new Map<string, number>() };
        trackMediaRequests(viewer, seekLog);
        await joinSharedLockedRoom(viewer, roomId);
        await expectSeeksToFollow(page, viewer, label);
        console.log(`[${label}] requests:\n${seekLog.log.join('\n')}`);
        await viewerContext.close();
    });
}

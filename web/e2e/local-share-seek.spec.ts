import { expect, type Page, test } from '@playwright/test';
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

for (const [label, file] of FILES) {
    test(`shared local file ${label}: seeks keep playing on owner and viewer`, async ({
        page,
        browser,
    }) => {
        test.setTimeout(180_000);
        const roomId = await createRandomRoom(page);
        await page.addInitScript(() => {
            Reflect.deleteProperty(window, 'showOpenFilePicker');
        });
        await page.reload();
        await expect(page.getByLabel('playlist')).toBeVisible({ timeout: TIMEOUTS.ui });

        const chooser = page.waitForEvent('filechooser');
        await page.getByRole('button', { name: 'Share Local File' }).click();
        await (await chooser).setFiles(file);
        await expectReady(page, 0);

        const viewerContext = await browser.newContext();
        const viewer = await viewerContext.newPage();
        const started = new Map<string, number>();
        const log: string[] = [];
        viewer.on('request', (request) => {
            if (request.url().includes('/api/media/local/')) {
                started.set(request.url(), Date.now());
            }
        });
        viewer.on('response', (response) => {
            if (response.url().includes('/api/media/local/')) {
                const h = response.request().headers();
                const t0 = started.get(response.url()) ?? Date.now();
                log.push(
                    `range=${h.range ?? '-'} status=${response.status()} ` +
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
        await joinRoom(viewer, roomId);
        await expectReady(viewer, 0);

        await togglePlayback(page);
        await expectPlaying(viewer);

        const targets = [45, 10, 55, 3, 30];
        for (const target of targets) {
            const began = Date.now();
            await seek(page, target);
            await expect
                .poll(
                    async () => Math.abs(((await mediaState(viewer))?.currentTime ?? -99) - target),
                    {
                        timeout: TIMEOUTS.playback,
                    },
                )
                .toBeLessThan(1);
            const err = await viewer.evaluate(
                () => document.querySelector('video')?.error?.code ?? null,
            );
            expect(err).toBeNull();
            await expect(viewer.getByText('Something went wrong.')).toHaveCount(0);
            await expect(page.getByText('Something went wrong.')).toHaveCount(0);
            console.log(
                `[${label}] seek ${target}s: viewer settled in ${Date.now() - began}ms, error=${err}`,
            );
        }
        console.log(`[${label}] requests:\n${log.join('\n')}`);
        await viewerContext.close();
    });
}

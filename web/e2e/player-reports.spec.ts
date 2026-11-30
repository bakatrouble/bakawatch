import { expect, test } from '@playwright/test';

import { MEDIA } from './support/config';
import {
    addMedia,
    createRandomRoom,
    expectErrorRow,
    expectPlaying,
    expectReady,
    joinRoom,
    playlistRows,
    recordSocketFrames,
    togglePlayback,
} from './support/helpers';

// Player write-backs: the owner's player reports a failed load and
// a missing duration to the room.

test('a player that cannot load the current item marks it failed for the room', async ({
    page,
    browser,
}) => {
    const roomId = await createRandomRoom(page);
    const viewer = await browser.newContext();
    const viewerPage = await viewer.newPage();
    const viewerFrames = recordSocketFrames(viewerPage);
    await joinRoom(viewerPage, roomId);

    // The URL resolves as a direct file, then the browser refuses its bytes.
    await addMedia(page, MEDIA.broken);

    // The owner's player reports the failure once its own retry gave up.
    await expectErrorRow(page, 0);
    // The viewer, who cannot retry, sees the item failed with the player's error.
    // oxlint-disable-next-line e2e/no-content-assertions -- the player's reported failure code is the state under test
    await expect(playlistRows(viewerPage).nth(0)).toContainText('code 4');
    // The viewer's own presence heartbeat carries the same failed state; it must
    // never be nacked (finding).
    expect(await viewerFrames.filter((frame) => frame.includes('invalid_payload'))).toEqual([]);
});

test('an item without a known duration gets one from the owner player', async ({ page }) => {
    const frames = recordSocketFrames(page);
    await createRandomRoom(page);
    // The extensionless alias is a relay plan: the server's ffprobe reads only
    // direct upstream URLs, so the item starts without a duration.
    await addMedia(page, MEDIA.shortGeneric);
    await expectReady(page, 0);
    await togglePlayback(page);
    await expectPlaying(page);

    const sent = () =>
        frames.some(
            (frame) => frame.startsWith('>') && frame.includes('"type":"playlist:item:duration"'),
        );
    await expect.poll(sent).toBe(true);

    // The server stored it: a room frame now carries the length (the clip is 3 s).
    const echoed = () =>
        frames.flatMap((frame) =>
            frame.startsWith('<')
                ? [...frame.matchAll(/"durationSeconds":(?<duration>[0-9.]+)/g)].map((match) =>
                      Number(match.groups?.duration),
                  )
                : [],
        );
    await expect.poll(() => echoed().some((secs) => secs > 2 && secs < 4)).toBe(true);
});

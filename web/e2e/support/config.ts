// Shared ports, URLs and timeouts for the web e2e suite. Every value is
// overridable from the environment so `mise run e2e` (scripts/web-e2e.py) can move the whole
// run onto free ports.
import { tmpdir } from 'node:os';
import { join } from 'node:path';

export const APP_PORT = Number(process.env.E2E_APP_PORT ?? 4310);
export const VITE_PORT = Number(process.env.E2E_VITE_PORT ?? 5310);
export const FIXTURE_PORT = Number(process.env.E2E_FIXTURE_PORT ?? 4410);

export const APP_URL = `http://127.0.0.1:${APP_PORT}`;
export const FIXTURE_URL = `http://127.0.0.1:${FIXTURE_PORT}`;

/** Local media fixtures (see support/fixture-server.mjs). */
export const MEDIA = {
    /** ~3 s clip; ends quickly for the auto-advance test. */
    short: `${FIXTURE_URL}/cors/short.webm`,
    /** ~15 s clip; long enough for the +10 s seek. */
    long: `${FIXTURE_URL}/cors/long.webm`,
    /** ~15 s 21:9 clip: letterbox bars in the room's 16:9 stage. */
    wide: `${FIXTURE_URL}/cors/wide.webm`,
    /** Same clip without CORS headers (relay-plan fixture). */
    shortNoCors: `${FIXTURE_URL}/no-cors/short.webm`,
    /**
     * Extensionless alias of the no-CORS clip: the resolver cannot take the
     * native fast path, so yt-dlp's generic extractor resolves it and the
     * loopback host makes it a relay plan with a minted proxy URL.
     */
    shortGeneric: `${FIXTURE_URL}/no-cors/generic`,
    /** Extensionless alias the retry test starts as a 404 (its own path). */
    retryGeneric: `${FIXTURE_URL}/no-cors/generic-retry`,
    /** Resolves as a direct file, but the bytes do not decode: the player fails on it. */
    broken: `${FIXTURE_URL}/no-cors/broken.webm`,
    /** `.ts` is rejected by the resolver before any fetch. */
    unsupported: `${FIXTURE_URL}/cors/unsupported.ts`,
    /** Not media at all, for the "Will it play?" tester. */
    notMedia: `${FIXTURE_URL}/text/nope`,
};

/** Passwords are above the server's 12-character minimum. */
// The fake Jellyfin the fixture host serves under /jellyfin/ (SYNC-247). The
// debug server reads the same base and key from MEDIA__JELLYFIN_* in
// playwright.config.ts; the fixture server checks the key.
export const JELLYFIN = {
    base: `${FIXTURE_URL}/jellyfin`,
    key: 'e2e-jellyfin-key',
};

export const PASSWORD = 'e2e-password-123';
export const NEW_PASSWORD = 'e2e-password-456';

/** Admin account bootstrapped by support/global-setup.ts. */
export const ADMIN_USERNAME = 'e2e-admin';
export const ADMIN_PASSWORD = 'e2e-admin-password-1';

/** A URL on the private network that is not in the allow list. */
export const BLOCKED_URL = 'http://10.0.0.1/x.webm';

/** Generated clips on disk (fixture-server.mjs creates them once per run). */
export const MEDIA_DIR = join(tmpdir(), 'bakawatch-e2e-media');
export const CLIP_FILES = {
    short: join(MEDIA_DIR, 'short.webm'),
    long: join(MEDIA_DIR, 'long.webm'),
    big: join(MEDIA_DIR, 'big.webm'),
    tail: join(MEDIA_DIR, 'tail.mp4'),
};

export const TIMEOUTS = {
    /** A resolve round-trip against the local fixture host. */
    resolve: 15_000,
    /** A cross-context snapshot/presence round-trip. */
    ui: 10_000,
    /** Media element reaches `playing`/advances. */
    playback: 15_000,
};

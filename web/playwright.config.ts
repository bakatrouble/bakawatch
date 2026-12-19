// Playwright config for the bakawatch web app e2e suite.
//
// `mise run e2e` (scripts/web-e2e.py) is the entry point: it builds the debug
// binary, owns a kevy instance through scripts/test-suite.py and passes the
// store URLs here.
// The webServer entries start the fixture media host, the Vite dev server and
// the debug server (which reverse-proxies Vite for non-`/api/` paths).
import { defineConfig, devices } from '@playwright/test';

import {
    APP_PORT,
    APP_URL,
    FIXTURE_PORT,
    FIXTURE_URL,
    JELLYFIN,
    TIMEOUTS,
    VITE_PORT,
} from './e2e/support/config';

const NETWORK_ENABLED = process.env.E2E_NETWORK === '1';

export default defineConfig({
    testDir: './e2e',
    outputDir: process.env.E2E_OUTPUT_DIR ?? '/tmp/opencode/pw-artifacts',
    fullyParallel: true,
    // One server per run: keep the pressure on it predictable.
    workers: Number(process.env.E2E_WORKERS ?? 4),
    retries: 0,
    forbidOnly: true,
    reporter: [['list']],
    timeout: 90_000,
    expect: { timeout: TIMEOUTS.ui },
    globalSetup: './e2e/support/global-setup.ts',
    use: {
        baseURL: APP_URL,
        headless: true,
        // Rooms sync playback programmatically; without this the receiving
        // tab would refuse the autoplay Chromium treats as un-gestured.
        launchOptions: { args: ['--autoplay-policy=no-user-gesture-required'] },
        trace: 'off',
        video: 'off',
        screenshot: 'off',
    },
    projects: [
        {
            name: 'chromium',
            testIgnore: /\.network\.spec\.ts$/,
            use: { ...devices['Desktop Chrome'] },
        },
        ...(NETWORK_ENABLED
            ? [
                  {
                      name: 'network',
                      testMatch: /\.network\.spec\.ts$/,
                      use: { ...devices['Desktop Chrome'] },
                  },
              ]
            : []),
    ],
    webServer: [
        {
            command: 'node e2e/support/fixture-server.js',
            env: { E2E_FIXTURE_PORT: String(FIXTURE_PORT) },
            reuseExistingServer: false,
            stdout: 'pipe',
            timeout: 120_000,
            url: `${FIXTURE_URL}/health`,
        },
        {
            command: `bun x vp dev --port ${VITE_PORT} --strictPort --host 127.0.0.1`,
            // The telemetry spec turns the browser SDK on through a mocked
            // GET /api/telemetry; the dev build starts it only with this.
            env: { VITE_TELEMETRY: '1' },
            reuseExistingServer: false,
            stdout: 'pipe',
            timeout: 180_000,
            url: `http://127.0.0.1:${VITE_PORT}`,
        },
        {
            command: [
                '../target/debug/bakawatch',
                'serve',
                '--port',
                String(APP_PORT),
                '--valkey-url',
                '"$VALKEY_TEST_URL"',
                '--database-url',
                '"$E2E_DATABASE_URL"',
                '--proxy-allow-private-hosts',
                '127.0.0.1',
                '--password-min-length',
                '12',
            ].join(' '),
            env: {
                MEDIA__JELLYFIN_API_KEY: JELLYFIN.key,
                MEDIA__JELLYFIN_BASE_URL: JELLYFIN.base,
                WEB_DEV_URL: `http://127.0.0.1:${VITE_PORT}`,
            },
            reuseExistingServer: false,
            stderr: 'pipe',
            stdout: 'pipe',
            timeout: 180_000,
            url: `${APP_URL}/api/auth/policy`,
        },
    ],
});

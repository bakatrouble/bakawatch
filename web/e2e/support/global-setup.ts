// Global setup: bootstrap the site admin through the real CLI against the
// same store the test server uses (`bakawatch admin create`). The server is
// started by Playwright's `webServer` before this runs, but the CLI talks to
// the store directly, so it does not need the HTTP server.
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { ADMIN_PASSWORD, ADMIN_USERNAME } from './config';

const BINARY = fileURLToPath(new URL('../../../target/debug/bakawatch', import.meta.url));

export default function globalSetup(): void {
    const valkeyUrl = process.env.VALKEY_TEST_URL;
    const databaseUrl = process.env.E2E_DATABASE_URL;
    if (!valkeyUrl || !databaseUrl) {
        throw new Error('E2E needs VALKEY_TEST_URL and E2E_DATABASE_URL (run scripts/web-e2e.py)');
    }
    const result = spawnSync(
        BINARY,
        [
            '--valkey-url',
            valkeyUrl,
            '--database-url',
            databaseUrl,
            'admin',
            'create',
            ADMIN_USERNAME,
        ],
        { input: `${ADMIN_PASSWORD}\n`, encoding: 'utf8' },
    );
    if (result.status !== 0) {
        throw new Error(`admin create failed (${result.status}): ${result.stderr}`);
    }
}

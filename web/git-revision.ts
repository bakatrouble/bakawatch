import { execFileSync } from 'node:child_process';

/**
 * The git revision this web build is made from. `GIT_SHA` wins when the
 * caller sets it (the Docker build, where `.git` is not in the build
 * context); otherwise `git rev-parse HEAD` in the checkout; otherwise
 * `unknown`. Read by the Vite and Vitest configs, which define it as
 * `__APP_GIT_SHA__`.
 */
export function gitRevision(): string {
    const fromEnv = process.env.GIT_SHA?.trim();
    if (fromEnv) {
        return fromEnv;
    }
    try {
        const sha = execFileSync('git', ['rev-parse', 'HEAD'], {
            encoding: 'utf8',
            stdio: ['ignore', 'pipe', 'ignore'],
        }).trim();
        return sha || 'unknown';
    } catch {
        return 'unknown';
    }
}

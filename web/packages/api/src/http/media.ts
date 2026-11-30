// POST /api/media/check (src/routes/media/check.rs) through the generated
// SDK, adapted to the shared MediaCheckResult shape.

import { logApiFailure } from '@bakawatch/shared/telemetry/events.ts';
import type { CheckFailure, CheckSuccess } from '../generated';
import { checkHandler as checkHandlerSdk } from '../generated';
import { ApiError, type MediaCheckResult } from '../types';
import { problemFrom, problemText } from './problem';
import { networkError } from './shared';

// POST /api/media/check request shape (src/routes/media/check.rs reads `url`).
export interface MediaCheckRequest {
    url: string;
}

// POST /api/media/check, adapted to the shared MediaCheckResult shape.
// The spec types the 200 body as CheckSuccess, but the server also answers
// CheckFailure bodies with 200, so the verdict is narrowed at runtime.
export async function checkMedia(input: MediaCheckRequest): Promise<MediaCheckResult> {
    const startedAt = Date.now();
    const result = await checkHandlerSdk({ body: { url: input.url } });
    if (result.error === undefined && result.data !== undefined) {
        return toResult(result.data as CheckSuccess | CheckFailure);
    }
    if (result.response === undefined) {
        logApiFailure('POST', '/api/media/check', 0, Date.now() - startedAt);
        throw networkError();
    }
    const problem = problemFrom(result.response, result.error);
    if (result.response.status === 400) {
        // Not a URL at all: surface as unplayable, mirroring the mock client's invalid-url mapping.
        const url = input.url.trim();
        return {
            playable: false,
            url,
            title: url,
            playbackMode: 'direct',
            reason: 'invalid-url',
            message: problemText(problem, 'Paste a valid http(s) URL.'),
        };
    }
    logApiFailure('POST', '/api/media/check', result.response.status, Date.now() - startedAt);
    throw new ApiError(
        'check-failed',
        problemText(problem, `Media check failed (HTTP ${result.response.status}).`),
    );
}

function toResult(data: CheckSuccess | CheckFailure): MediaCheckResult {
    if (data.playable) {
        const success = data as CheckSuccess;
        return {
            playable: true,
            url: success.url,
            title: success.title,
            playbackMode: success.playbackMode,
            message: success.message,
        };
    }
    const failure = data as CheckFailure;
    return {
        playable: false,
        url: failure.url,
        title: failure.title,
        playbackMode: 'direct',
        reason: failure.failureReason,
        message: failure.message,
    };
}

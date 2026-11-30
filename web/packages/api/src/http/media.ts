// POST /api/media/check (src/routes/media/check.rs) through the generated
// SDK, adapted to the shared MediaCheckResult shape.

import { logApiFailure } from '@bakawatch/shared/telemetry/events.ts';

import {
    type CheckFailure,
    type CheckSuccess,
    checkHandler as checkHandlerSdk,
} from '../generated';
import { ApiError, type MediaCheckResult } from '../types';
import { problemFrom, problemText } from './problem';
import { networkError } from './shared';

// POST /api/media/check request shape (src/routes/media/check.rs reads `url`).
export interface MediaCheckRequest {
    url: string;
}

// A failed answer: problem details plus the status. A network-level failure
// (no response) logs 0 and throws the network error.
interface MediaFailure {
    problem: ReturnType<typeof problemFrom>;
    status: number;
}

function mediaFailure(
    result: { error?: unknown; response?: Response },
    startedAt: number,
): MediaFailure {
    const { response } = result;
    if (response === undefined) {
        logApiFailure('POST', '/api/media/check', 0, Date.now() - startedAt);
        throw networkError();
    }
    return { problem: problemFrom(response, result.error), status: response.status };
}

function invalidUrlResult(url: string, problem: ReturnType<typeof problemFrom>): MediaCheckResult {
    return {
        message: problemText(problem, 'Paste a valid http(s) URL.'),
        playable: false,
        playbackMode: 'direct',
        reason: 'invalid-url',
        title: url,
        url,
    };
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
    const { problem, status } = mediaFailure(result, startedAt);
    if (status === 400) {
        // Not a URL at all: surface as unplayable, mirroring the mock client's invalid-url mapping.
        return invalidUrlResult(input.url.trim(), problem);
    }
    logApiFailure('POST', '/api/media/check', status, Date.now() - startedAt);
    throw new ApiError(
        'check-failed',
        problemText(problem, `Media check failed (HTTP ${status}).`),
    );
}

function toResult(data: CheckSuccess | CheckFailure): MediaCheckResult {
    if (data.playable) {
        const success = data as CheckSuccess;
        return {
            message: success.message,
            playable: true,
            playbackMode: success.playbackMode,
            title: success.title,
            url: success.url,
        };
    }
    const failure = data as CheckFailure;
    return {
        message: failure.message,
        playable: false,
        playbackMode: 'direct',
        reason: failure.failureReason,
        title: failure.title,
        url: failure.url,
    };
}

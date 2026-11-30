import { describe, expect, it, vi } from 'vitest';

import { addPlaylistUrl } from '../../src/http/playlist';
import { ApiError } from '../../src/types';

const { addUrlMock } = vi.hoisted(() => ({ addUrlMock: vi.fn() }));

vi.mock('../../src/generated', () => ({
    addLocalHandler: vi.fn(),
    addUrlHandler: addUrlMock,
    importHandler: vi.fn(),
    moveHandler: vi.fn(),
    removeHandler: vi.fn(),
    retryHandler: vi.fn(),
}));

vi.mock('../../src/realtime/ws', () => ({
    readAnonymousIdentity: (): null => null,
}));

vi.mock('@bakawatch/shared/telemetry/events.ts', () => ({
    logApiFailure: (): void => undefined,
}));

function refusal(status: number, type: string, detail: string): void {
    addUrlMock.mockResolvedValueOnce({
        data: undefined,
        error: { detail, status, title: 'Bad Request', type },
        response: Response.json({ detail, type }, { status }),
    });
}

async function rejectionOf(promise: Promise<unknown>): Promise<ApiError> {
    try {
        await promise;
    } catch (error) {
        expect(error).toBeInstanceOf(ApiError);
        return error as ApiError;
    }
    throw new Error('expected the call to reject');
}

describe('addPlaylistUrl failures', () => {
    it('turns a private-IP refusal into a sentence with the submitted host', async () => {
        refusal(400, 'bakawatch:problem:ssrf_blocked', 'blocked IP address: 10.0.0.3');
        const error = await rejectionOf(addPlaylistUrl('room-1', 'http://10.0.0.3/x.webm'));
        expect(error.code).toBe('ssrf-blocked');
        expect(error.message).toBe(
            'This address (10.0.0.3) is on a private network and is not allowed on this server.',
        );
    });

    it('names the host for a blocked hostname', async () => {
        refusal(400, 'bakawatch:problem:ssrf_blocked', 'blocked hostname: metadata.internal');
        const error = await rejectionOf(
            addPlaylistUrl('room-1', 'http://metadata.internal/latest'),
        );
        expect(error.message).toBe('This host (metadata.internal) is not allowed on this server.');
    });

    it('passes an unknown SSRF detail through unchanged', async () => {
        refusal(400, 'bakawatch:problem:ssrf_blocked', 'only http and https URLs are allowed');
        const error = await rejectionOf(addPlaylistUrl('room-1', 'ftp://example.com/a'));
        expect(error.code).toBe('ssrf-blocked');
        expect(error.message).toBe('only http and https URLs are allowed');
    });

    it.each([
        {
            code: 'unprocessable_entity',
            label: '422 unprocessable_entity',
            status: 422,
            title: 'Unprocessable Entity',
        },
        {
            code: 'unsupported_media_type',
            label: '415 unsupported_media_type',
            status: 415,
            title: 'Unsupported Media Type',
        },
        { code: 'bad_request', label: '400 bad_request', status: 400, title: 'Bad Request' },
        {
            code: 'invalid_payload',
            label: '400 invalid_payload',
            status: 400,
            title: 'Bad Request',
        },
    ])(
        'answers a malformed body ($label) with the refused-request sentence',
        async ({ code, status, title }) => {
            const type = `bakawatch:problem:${code}`;
            addUrlMock.mockResolvedValueOnce({
                data: undefined,
                error: { status, title, type },
                response: Response.json({ status, title, type }, { status }),
            });
            const error = await rejectionOf(addPlaylistUrl('room-1', 'https://example.com/a.mp4'));
            expect(error.code).toBe('playlist-malformed');
            expect(error.message).toBe('Queue failed: the server did not accept the request.');
        },
    );

    it('keeps the title and status for a problem with no malformed body', async () => {
        const type = 'bakawatch:problem:room_not_found';
        addUrlMock.mockResolvedValueOnce({
            data: undefined,
            error: { status: 404, title: 'Not Found', type },
            response: new Response('{}', { status: 404 }),
        });
        const error = await rejectionOf(addPlaylistUrl('room-1', 'https://example.com/a.mp4'));
        expect(error.code).toBe('not-found');
    });

    it('reports an unreachable server as a network error', async () => {
        addUrlMock.mockResolvedValueOnce({
            data: undefined,
            error: undefined,
            response: undefined,
        });
        const error = await rejectionOf(addPlaylistUrl('room-1', 'https://example.com/a'));
        expect(error.code).toBe('network-error');
        expect(error.message).toBe('Could not reach the server.');
    });
});

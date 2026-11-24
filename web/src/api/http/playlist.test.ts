import { describe, expect, it, vi } from 'vitest';
import { ApiError } from '../types';
import { addPlaylistUrl } from './playlist';

const { addUrlMock } = vi.hoisted(() => ({ addUrlMock: vi.fn() }));

vi.mock('../generated', () => ({
    addLocalHandler: vi.fn(),
    addUrlHandler: addUrlMock,
    importHandler: vi.fn(),
    moveHandler: vi.fn(),
    removeHandler: vi.fn(),
    renameHandler: vi.fn(),
    retryHandler: vi.fn(),
}));

vi.mock('../../realtime/ws', () => ({
    readAnonymousIdentity: (): null => null,
}));

vi.mock('../../telemetry/events', () => ({
    logApiFailure: (): void => undefined,
}));

function refusal(status: number, type: string, detail: string): void {
    addUrlMock.mockResolvedValueOnce({
        data: undefined,
        error: { type, title: 'Bad Request', status, detail },
        response: new Response(JSON.stringify({ type, detail }), { status }),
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

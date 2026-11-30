import { describe, expect, it } from 'vitest';
import { isMalformedBody, PROBLEM_TYPE, problemFrom, problemText } from '../../src/http/problem';

function response(status: number): Response {
    return new Response(null, { status });
}

describe('problemFrom', () => {
    it('reads type, code, status, title and detail from a problem body', () => {
        const problem = problemFrom(response(404), {
            type: 'bakawatch:problem:room_not_found',
            title: 'Not Found',
            status: 404,
            detail: 'no such room',
            error: 'room_not_found',
        });
        expect(problem.type).toBe('bakawatch:problem:room_not_found');
        expect(problem.code).toBe('room_not_found');
        expect(problem.status).toBe(404);
        expect(problem.title).toBe('Not Found');
        expect(problem.detail).toBe('no such room');
    });

    it('leaves detail undefined when the body has none', () => {
        const problem = problemFrom(response(403), {
            type: 'bakawatch:problem:forbidden',
            title: 'Forbidden',
            status: 403,
            error: 'forbidden',
        });
        expect(problem.detail).toBeUndefined();
    });

    it('ignores the error member and reads the code from type', () => {
        const problem = problemFrom(response(400), {
            type: 'bakawatch:problem:confirm_mismatch',
            title: 'Bad Request',
            status: 400,
            error: 'something_else',
        });
        expect(problem.type).toBe(PROBLEM_TYPE.confirmMismatch);
        expect(problem.code).toBe('confirm_mismatch');
    });

    it('decodes a percent-encoded code', () => {
        const problem = problemFrom(response(403), {
            type: 'bakawatch:problem:Forbidden%20redirect',
            title: 'Forbidden',
            status: 403,
        });
        expect(problem.code).toBe('Forbidden redirect');
    });

    it('returns an empty type for a body that is not a problem', () => {
        const problem = problemFrom(response(500), { error: 'internal_error' });
        expect(problem.type).toBe('');
        expect(problem.code).toBe('');
        expect(problem.status).toBe(500);
        expect(problem.detail).toBeUndefined();
    });

    it('takes the status from the response when the body has none', () => {
        const problem = problemFrom(response(502), undefined);
        expect(problem.status).toBe(502);
        expect(problem.type).toBe('');
    });
});

describe('problemText', () => {
    it('shows the detail when present', () => {
        const problem = problemFrom(response(400), {
            type: 'bakawatch:problem:owned_rooms',
            title: 'Bad Request',
            status: 400,
            detail: 'delete or transfer owned rooms first',
        });
        expect(problemText(problem, 'fallback')).toBe('delete or transfer owned rooms first');
    });

    it('shows title and status when there is no detail', () => {
        const problem = problemFrom(response(404), {
            type: 'bakawatch:problem:room_not_found',
            title: 'Not Found',
            status: 404,
        });
        expect(problemText(problem, 'fallback')).toBe('Not Found (404)');
    });

    it('uses the fallback only when the body is not a problem', () => {
        const problem = problemFrom(response(500), { error: 'internal_error' });
        expect(problemText(problem, 'Delete failed (HTTP 500).')).toBe('Delete failed (HTTP 500).');
    });
});

describe('isMalformedBody', () => {
    const problemOf = (status: number, code: string): ReturnType<typeof problemFrom> =>
        problemFrom(response(status), {
            type: `bakawatch:problem:${code}`,
            title: 'x',
            status,
        });

    it.each([
        [400, 'bad_request'],
        [415, 'unsupported_media_type'],
        [422, 'unprocessable_entity'],
        [400, 'invalid_payload'],
    ])('reads %i %s as a malformed body', (status, code) => {
        expect(isMalformedBody(status, problemOf(status, code))).toBe(true);
    });

    it('leaves handler refusals with their own codes alone', () => {
        expect(isMalformedBody(400, problemOf(400, 'ssrf_blocked'))).toBe(false);
        expect(isMalformedBody(404, problemOf(404, 'room_not_found'))).toBe(false);
    });
});

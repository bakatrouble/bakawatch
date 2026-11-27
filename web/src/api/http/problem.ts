// RFC 9457 problem details from the backend (src/http_problem.rs). Every
// HTTP error answer is application/problem+json. The web branches on the
// whole `type` value (compare against PROBLEM_TYPE); `title` and `status`
// describe the answer for display; `detail` is the handler's human message
// when it has one. The `error` member is not read here.

export const PROBLEM_TYPE_PREFIX = 'bakawatch:problem:';

// Full `type` values the web branches on.
export const PROBLEM_TYPE = {
    accountDisabled: 'bakawatch:problem:account_disabled',
    confirmMismatch: 'bakawatch:problem:confirm_mismatch',
    createForbidden: 'bakawatch:problem:create_forbidden',
    customSlugRequiresLogin: 'bakawatch:problem:custom_slug_requires_login',
    currentPasswordRequired: 'bakawatch:problem:current_password_required',
    forbidden: 'bakawatch:problem:forbidden',
    invalidCurrentPassword: 'bakawatch:problem:invalid_current_password',
    invalidDisplayName: 'bakawatch:problem:invalid_display_name',
    invalidPayload: 'bakawatch:problem:invalid_payload',
    invalidUsername: 'bakawatch:problem:invalid_username',
    lastLoginMethod: 'bakawatch:problem:last_login_method',
    ownedRooms: 'bakawatch:problem:owned_rooms',
    passwordTooShort: 'bakawatch:problem:password_too_short',
    roomNotFound: 'bakawatch:problem:room_not_found',
    playlistLimit: 'bakawatch:problem:playlist_limit',
    playlistPreviewRequired: 'bakawatch:problem:playlist_preview_required',
    selfActionForbidden: 'bakawatch:problem:self_action_forbidden',
    slugInvalid: 'bakawatch:problem:slug_invalid',
    ssrfBlocked: 'bakawatch:problem:ssrf_blocked',
    slugTaken: 'bakawatch:problem:slug_taken',
    targetNotInRoom: 'bakawatch:problem:target_not_in_room',
    cannotChangeOwner: 'bakawatch:problem:cannot_change_owner',
    unauthorized: 'bakawatch:problem:unauthorized',
    unknownProvider: 'bakawatch:problem:unknown_provider',
    usernameTaken: 'bakawatch:problem:username_taken',
} as const;

// A failed HTTP answer. `type` is '' when the body is not a problem (for
// example a network-level or non-JSON answer), and the other fields then
// hold the status alone.
export class ProblemError extends Error {
    readonly type: string;
    // `type` without the prefix; for logs and display only. Branch on `type`.
    readonly code: string;
    readonly status: number;
    readonly title: string;
    readonly detail: string | undefined;

    constructor(fields: {
        type: string;
        code: string;
        status: number;
        title: string;
        detail: string | undefined;
    }) {
        super(fields.detail ?? fields.title);
        this.name = 'ProblemError';
        this.type = fields.type;
        this.code = fields.code;
        this.status = fields.status;
        this.title = fields.title;
        this.detail = fields.detail;
    }
}

// Read the problem from a failed answer. `response` supplies the status when
// the body does not carry one; `body` is the parsed body the SDK returned.
export function problemFrom(response: Response | undefined, body: unknown): ProblemError {
    const status = response?.status ?? 0;
    const record: Record<string, unknown> =
        typeof body === 'object' && body !== null ? (body as Record<string, unknown>) : {};
    const type = typeof record.type === 'string' ? record.type : '';
    if (!type.startsWith(PROBLEM_TYPE_PREFIX)) {
        return new ProblemError({ type: '', code: '', status, title: '', detail: undefined });
    }
    const detail =
        typeof record.detail === 'string' && record.detail !== '' ? record.detail : undefined;
    return new ProblemError({
        type,
        code: decodeCode(type.slice(PROBLEM_TYPE_PREFIX.length)),
        status: typeof record.status === 'number' ? record.status : status,
        title: typeof record.title === 'string' ? record.title : '',
        detail,
    });
}

// Text to show for a failed answer: the handler's `detail` when it has one,
// otherwise the title and status ("Not Found (404)"). `fallback` is used
// only when the body is not a problem at all.
export function problemText(problem: ProblemError, fallback: string): string {
    if (problem.type === '') {
        return fallback;
    }
    if (problem.detail !== undefined) {
        return problem.detail;
    }
    return `${problem.title || 'Request failed'} (${problem.status})`;
}

// The server refused the request body itself, before the handler ran: a body
// that is not JSON (400 bad_request), a body that does not fit the request
// (422 unprocessable_entity), a body without a JSON content type (415), or
// a handler's invalid_payload. Sending the same body again gives the same
// answer, so this is not something the user fixes by retrying.
export function isMalformedBody(status: number, problem: ProblemError): boolean {
    return (
        problem.type === PROBLEM_TYPE.invalidPayload ||
        status === 415 ||
        status === 422 ||
        (status === 400 && problem.code === 'bad_request')
    );
}

function decodeCode(encoded: string): string {
    try {
        return decodeURIComponent(encoded);
    } catch {
        return encoded;
    }
}

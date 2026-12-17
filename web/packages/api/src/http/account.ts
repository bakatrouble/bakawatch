// POST /api/account/password (src/auth/account_routes.rs) and GET /api/me
// (src/routes/account/me.rs), both through the generated SDK.

import { logApiFailure, logAuthOutcome } from '@bakawatch/shared/telemetry/events.ts';

import {
    type MeResponse as MeApiResponse,
    changePassword as changePasswordSdk,
    deleteAccount as deleteAccountSdk,
    me as meSdk,
    setDisplayName as setDisplayNameSdk,
} from '../generated';
import { ApiError, type MeResponse } from '../types';
import { PROBLEM_TYPE, problemFrom, problemText } from './problem';
import { networkError } from './shared';

// POST /api/account/password request shape (src/auth/account_routes.rs
// PasswordRequest): currentPassword is required only when the account
// already has a password.
export interface PasswordChangeRequest {
    currentPassword?: string;
    newPassword: string;
}

type Problem = ReturnType<typeof problemFrom>;

function logPasswordChangeFailure(startedAt: number, status: number): void {
    logApiFailure('POST', '/api/account/password', status, Date.now() - startedAt);
    logAuthOutcome('password-change', 'error', status);
}

function throwPasswordChangeBadRequest(problem: Problem): never {
    if (problem.type === PROBLEM_TYPE.currentPasswordRequired) {
        throw new ApiError('current-password-required', 'Current password is required.');
    }
    if (problem.type === PROBLEM_TYPE.passwordTooShort) {
        throw new ApiError(
            'password-too-short',
            problemText(problem, 'New password is too short.'),
        );
    }
    throw new ApiError('password-failed', problemText(problem, 'Password change failed.'));
}

function throwPasswordChangeForbidden(problem: Problem): never {
    if (problem.type === PROBLEM_TYPE.invalidCurrentPassword) {
        throw new ApiError('wrong-password', 'Current password is wrong.');
    }
    throw new ApiError('local-auth-disabled', 'Local accounts are disabled.');
}

function throwPasswordChangeError(status: number, problem: Problem): never {
    if (status === 401) {
        throw new ApiError('not-authenticated', 'Log in first.');
    }
    if (status === 400) {
        throwPasswordChangeBadRequest(problem);
    }
    if (status === 403) {
        throwPasswordChangeForbidden(problem);
    }
    throw new ApiError(
        'password-failed',
        problemText(problem, `Password change failed (HTTP ${status}).`),
    );
}

function throwPasswordChangeFailure(
    startedAt: number,
    result: { error: unknown; response?: Response },
): never {
    if (result.response === undefined) {
        logPasswordChangeFailure(startedAt, 0);
        throw networkError();
    }
    const { status } = result.response;
    logPasswordChangeFailure(startedAt, status);
    throwPasswordChangeError(status, problemFrom(result.response, result.error));
}

// POST /api/account/password: 204 on success; the current session
// survives while every other session of the user is revoked.
export async function changePassword(input: PasswordChangeRequest): Promise<void> {
    const startedAt = Date.now();
    const result = await changePasswordSdk({
        body: {
            ...(input.currentPassword === undefined
                ? {}
                : { currentPassword: input.currentPassword }),
            newPassword: input.newPassword,
        },
    });
    if (result.error === undefined && result.data !== undefined) {
        logAuthOutcome('password-change', 'success', 204);
        return;
    }
    throwPasswordChangeFailure(startedAt, result);
}

function meResponseFromData(data: MeApiResponse): MeResponse {
    if (data.user === null || data.user === undefined) {
        return {
            canChooseSlug: data.canChooseSlug,
            canCreateRooms: data.canCreateRooms,
            displayName: null,
            hasPassword: false,
            loginMethods: data.loginMethods,
            role: null,
            userId: null,
            username: null,
        };
    }
    return {
        canChooseSlug: data.canChooseSlug,
        canCreateRooms: data.canCreateRooms,
        displayName: (data.user.displayName ?? null) as string | null,
        // loginMethods lists 'local' exactly when the account has a password.
        hasPassword: data.loginMethods.includes('local'),
        loginMethods: data.loginMethods,
        role: data.user.siteRole === 'admin' ? 'admin' : 'user',
        userId: data.user.id,
        username: data.user.username,
    };
}

// GET /api/me, adapted to the shared MeResponse shape.
export async function getMe(): Promise<MeResponse> {
    const startedAt = Date.now();
    const result = await meSdk();
    if (result.error === undefined && result.data !== undefined) {
        return meResponseFromData(result.data);
    }
    if (result.response === undefined) {
        logApiFailure('GET', '/api/me', 0, Date.now() - startedAt);
        throw networkError();
    }
    const { status } = result.response;
    logApiFailure('GET', '/api/me', status, Date.now() - startedAt);
    // 401 is the one answer that means logged out; every other status is a
    // failed lookup, and callers must not read it as a logged-out session.
    throw new ApiError(
        status === 401 ? 'not-authenticated' : 'me-failed',
        problemText(
            problemFrom(result.response, result.error),
            `Session lookup failed (HTTP ${result.response.status}).`,
        ),
    );
}

function throwSetDisplayNameError(status: number, problem: Problem): never {
    if (status === 401) {
        throw new ApiError('not-authenticated', 'Log in first.');
    }
    if (status === 400 && problem.type === PROBLEM_TYPE.invalidDisplayName) {
        throw new ApiError('invalid-display-name', problemText(problem, 'Invalid display name.'));
    }
    throw new ApiError(
        'display-name-failed',
        problemText(problem, `Display name save failed (HTTP ${status}).`),
    );
}

// POST /api/account/display-name: trim server-side; blank/null clears.
// 200 answers {displayName}; 400 invalid_display_name, 401 logged out.
export async function setDisplayName(displayName: string | null): Promise<string | null> {
    const startedAt = Date.now();
    const result = await setDisplayNameSdk({ body: { displayName } });
    if (result.error === undefined && result.data !== undefined) {
        return (result.data.displayName ?? null) as string | null;
    }
    if (result.response === undefined) {
        logApiFailure('POST', '/api/account/display-name', 0, Date.now() - startedAt);
        throw networkError();
    }
    const { status } = result.response;
    logApiFailure('POST', '/api/account/display-name', status, Date.now() - startedAt);
    throwSetDisplayNameError(status, problemFrom(result.response, result.error));
}

// DELETE /api/account: local accounts send the current password,
// OIDC-only accounts send the typed username. 200 answers {ok:true};
// 400 owned_rooms carries {rooms}; 403 is a bad confirmation.
interface DeleteAccountInput {
    currentPassword?: string;
    typedUsername?: string;
}

function deleteAccountBody(input: DeleteAccountInput) {
    return {
        ...(input.currentPassword === undefined ? {} : { currentPassword: input.currentPassword }),
        ...(input.typedUsername === undefined ? {} : { typedUsername: input.typedUsername }),
    };
}

function ownedRoomsError(body: unknown): ApiError & { rooms: string[] } {
    // The owned-room ids ride on the problem as the `rooms` member.
    const rooms =
        typeof body === 'object' && body !== null && 'rooms' in body && Array.isArray(body.rooms)
            ? (body.rooms as unknown[]).filter(
                  (roomId): roomId is string => typeof roomId === 'string',
              )
            : [];
    const err = new ApiError('owned-rooms', 'Delete or transfer your rooms first.') as ApiError & {
        rooms: string[];
    };
    err.rooms = rooms;
    return err;
}

function throwDeleteAccountBadRequest(status: number, problem: Problem, body: unknown): never {
    if (problem.type === PROBLEM_TYPE.ownedRooms) {
        throw ownedRoomsError(body);
    }
    if (problem.type === PROBLEM_TYPE.currentPasswordRequired) {
        throw new ApiError('current-password-required', 'Current password is required.');
    }
    throw new ApiError('delete-failed', problemText(problem, `Delete failed (HTTP ${status}).`));
}

function throwDeleteAccountForbidden(problem: Problem): never {
    if (problem.type === PROBLEM_TYPE.invalidCurrentPassword) {
        throw new ApiError('wrong-password', 'Current password is wrong.');
    }
    throw new ApiError('confirmation-mismatch', 'The typed name does not match.');
}

function throwDeleteAccountError(status: number, problem: Problem, body: unknown): never {
    if (status === 401) {
        throw new ApiError('not-authenticated', 'Log in first.');
    }
    if (status === 400) {
        throwDeleteAccountBadRequest(status, problem, body);
    }
    if (status === 403) {
        throwDeleteAccountForbidden(problem);
    }
    throw new ApiError('delete-failed', problemText(problem, `Delete failed (HTTP ${status}).`));
}

export async function deleteAccount(input: DeleteAccountInput): Promise<string[]> {
    const startedAt = Date.now();
    const result = await deleteAccountSdk({ body: deleteAccountBody(input) });
    if (result.error === undefined && result.data !== undefined) {
        return [];
    }
    if (result.response === undefined) {
        logApiFailure('DELETE', '/api/account', 0, Date.now() - startedAt);
        throw networkError();
    }
    const { status } = result.response;
    logApiFailure('DELETE', '/api/account', status, Date.now() - startedAt);
    throwDeleteAccountError(status, problemFrom(result.response, result.error), result.error);
}

// POST /api/account/password (src/auth/account_routes.rs) and GET /api/me
// (src/routes/me.rs), both through the generated SDK.

import { logApiFailure, logAuthOutcome } from '../../telemetry/events';
import {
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

// GET /api/me shapes (src/routes/me.rs MeResponse + MeUser).
export interface MeApiUser {
    id: string;
    username: string;
    displayName?: string | null;
    siteRole: string;
}

export interface MeApiResponse {
    user: MeApiUser | null;
    loginMethods: string[];
    canCreateRooms: boolean;
    canChooseSlug: boolean;
}

// POST /api/account/password: 204 on success; the current session
// survives while every other session of the user is revoked.
export async function changePassword(input: PasswordChangeRequest): Promise<void> {
    const startedAt = Date.now();
    const failed = (status: number): void => {
        logApiFailure('POST', '/api/account/password', status, Date.now() - startedAt);
        logAuthOutcome('password-change', 'error', status);
    };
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
    if (result.response === undefined) {
        failed(0);
        throw networkError();
    }
    const status = result.response.status;
    failed(status);
    const problem = problemFrom(result.response, result.error);
    if (status === 401) {
        throw new ApiError('not-authenticated', 'Log in first.');
    }
    if (status === 400 && problem.type === PROBLEM_TYPE.currentPasswordRequired) {
        throw new ApiError('current-password-required', 'Current password is required.');
    }
    if (status === 400 && problem.type === PROBLEM_TYPE.passwordTooShort) {
        throw new ApiError(
            'password-too-short',
            problemText(problem, 'New password is too short.'),
        );
    }
    if (status === 400) {
        throw new ApiError('password-failed', problemText(problem, 'Password change failed.'));
    }
    if (status === 403 && problem.type === PROBLEM_TYPE.invalidCurrentPassword) {
        throw new ApiError('wrong-password', 'Current password is wrong.');
    }
    if (status === 403) {
        throw new ApiError('local-auth-disabled', 'Local accounts are disabled.');
    }
    throw new ApiError(
        'password-failed',
        problemText(problem, `Password change failed (HTTP ${status}).`),
    );
}

// GET /api/me, adapted to the shared MeResponse shape.
export async function getMe(): Promise<MeResponse> {
    const startedAt = Date.now();
    const result = await meSdk();
    if (result.error === undefined && result.data !== undefined) {
        const data = result.data;
        if (data.user === null || data.user === undefined) {
            return {
                userId: null,
                username: null,
                displayName: null,
                role: null,
                loginMethods: data.loginMethods,
                hasPassword: false,
                canCreateRooms: data.canCreateRooms,
                canChooseSlug: data.canChooseSlug,
            };
        }
        return {
            userId: data.user.id,
            username: data.user.username,
            displayName: (data.user.displayName ?? null) as string | null,
            role: data.user.siteRole === 'admin' ? 'admin' : 'user',
            // loginMethods lists 'local' exactly when the account has a password.
            loginMethods: data.loginMethods,
            hasPassword: data.loginMethods.includes('local'),
            canCreateRooms: data.canCreateRooms,
            canChooseSlug: data.canChooseSlug,
        };
    }
    if (result.response === undefined) {
        logApiFailure('GET', '/api/me', 0, Date.now() - startedAt);
        throw networkError();
    }
    logApiFailure('GET', '/api/me', result.response.status, Date.now() - startedAt);
    throw new ApiError(
        'me-failed',
        problemText(
            problemFrom(result.response, result.error),
            `Session lookup failed (HTTP ${result.response.status}).`,
        ),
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
    const status = result.response.status;
    logApiFailure('POST', '/api/account/display-name', status, Date.now() - startedAt);
    const problem = problemFrom(result.response, result.error);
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

// DELETE /api/account: local accounts send the current password,
// OIDC-only accounts send the typed username. 200 answers {ok:true};
// 400 owned_rooms carries {rooms}; 403 is a bad confirmation.
export interface DeleteAccountInput {
    currentPassword?: string;
    typedUsername?: string;
}

export async function deleteAccount(input: DeleteAccountInput): Promise<string[]> {
    const startedAt = Date.now();
    const result = await deleteAccountSdk({
        body: {
            ...(input.currentPassword === undefined
                ? {}
                : { currentPassword: input.currentPassword }),
            ...(input.typedUsername === undefined ? {} : { typedUsername: input.typedUsername }),
        },
    });
    if (result.error === undefined && result.data !== undefined) {
        return [];
    }
    if (result.response === undefined) {
        logApiFailure('DELETE', '/api/account', 0, Date.now() - startedAt);
        throw networkError();
    }
    const status = result.response.status;
    logApiFailure('DELETE', '/api/account', status, Date.now() - startedAt);
    const body = result.error;
    const problem = problemFrom(result.response, body);
    if (status === 401) {
        throw new ApiError('not-authenticated', 'Log in first.');
    }
    if (status === 400 && problem.type === PROBLEM_TYPE.ownedRooms) {
        // The owned-room ids ride on the problem as the `rooms` member.
        const rooms =
            typeof body === 'object' &&
            body !== null &&
            'rooms' in body &&
            Array.isArray(body.rooms)
                ? (body.rooms as unknown[]).filter((r): r is string => typeof r === 'string')
                : [];
        const err = new ApiError(
            'owned-rooms',
            'Delete or transfer your rooms first.',
        ) as ApiError & {
            rooms: string[];
        };
        err.rooms = rooms;
        throw err;
    }
    if (status === 400 && problem.type === PROBLEM_TYPE.currentPasswordRequired) {
        throw new ApiError('current-password-required', 'Current password is required.');
    }
    if (status === 403 && problem.type === PROBLEM_TYPE.invalidCurrentPassword) {
        throw new ApiError('wrong-password', 'Current password is wrong.');
    }
    if (status === 403) {
        throw new ApiError('confirmation-mismatch', 'The typed name does not match.');
    }
    throw new ApiError('delete-failed', problemText(problem, `Delete failed (HTTP ${status}).`));
}

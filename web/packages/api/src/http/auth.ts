// POST /api/auth/* (src/auth/routes.rs) and the OIDC login navigation.
// Register, login, logout and unlink go through the generated SDK; the
// OIDC login/link endpoints answer 302 to the IdP, so those stay plain
// navigations, not fetch calls.

import { logApiFailure, logAuthOutcome } from '@bakawatch/shared/telemetry/events.ts';

import {
    login as loginSdk,
    logout as logoutSdk,
    oidcUnlink as oidcUnlinkSdk,
    policy as policySdk,
    register as registerSdk,
} from '../generated';
import { ApiError } from '../types';
import { PROBLEM_TYPE, problemFrom, problemText } from './problem';
import { API_BASE, networkError } from './shared';

// POST /api/auth/* request shapes (src/auth/routes.rs).
export interface AuthCredentials {
    username: string;
    password: string;
}

// Success shape for register (201) and login (200): AuthUser.
interface AuthApiUser {
    uid: string;
    username: string;
    siteRole: string;
}

type StatusLogger = (status: number) => void;

/** The parts of the generated SDK result the auth calls read. */
interface SdkResult<T> {
    data?: T;
    error?: unknown;
    response?: Response;
}

interface AuthFailure {
    problem: ReturnType<typeof problemFrom>;
    status: number;
}

/** The failed answer's status and problem body; a missing response is a network error. */
function failureFrom(result: SdkResult<unknown>, failed: StatusLogger): AuthFailure {
    if (result.response === undefined) {
        failed(0);
        throw networkError();
    }
    return {
        problem: problemFrom(result.response, result.error),
        status: result.response.status,
    };
}

// GET /api/auth/oidc/login (src/auth/oidc_routes.rs) answers 302 to the
// IdP, so the OIDC button is a plain navigation, not a fetch call.
export function startOidcLogin(): void {
    logAuthOutcome('oidc-login', 'started');
    window.location.assign(`${API_BASE}/api/auth/oidc/login`);
}

// GET /api/auth/oidc/link (src/auth/oidc_link.rs) requires a session and
// answers 302 to the IdP, so linking is a plain navigation like login.
export function startOidcLink(): void {
    logAuthOutcome('oidc-link', 'started');
    window.location.assign(`${API_BASE}/api/auth/oidc/link`);
}

function unlinkOidcError(status: number, problem: AuthFailure['problem']): ApiError {
    if (status === 401) {
        return new ApiError('not-authenticated', 'Log in first.');
    }
    if (status === 404) {
        return problem.type === PROBLEM_TYPE.unknownProvider
            ? new ApiError('unknown-provider', 'No such identity provider.')
            : new ApiError('not-linked', 'No linked OIDC identity found.');
    }
    if (status === 400) {
        return problem.type === PROBLEM_TYPE.lastLoginMethod
            ? new ApiError(
                  'last-login-method',
                  'Add a password before unlinking the last login method.',
              )
            : new ApiError('unlink-failed', problemText(problem, 'Unlink failed.'));
    }
    return new ApiError('unlink-failed', problemText(problem, `Unlink failed (HTTP ${status}).`));
}

function settleUnlink(result: SdkResult<unknown>, failed: StatusLogger): void {
    if (result.error === undefined && result.data !== undefined) {
        return;
    }
    const { problem, status } = failureFrom(result, failed);
    failed(status);
    throw unlinkOidcError(status, problem);
}

// DELETE /api/auth/oidc/link (src/auth/oidc_link.rs): the provider goes in
// the query (a JSON body with {provider} works too) and defaults to
// "oidc". 200 answers {ok:true}; 400 last_login_method means the unlink
// would leave no login method, 404 means nothing is linked.
export async function unlinkOidc(provider = 'oidc'): Promise<void> {
    const startedAt = Date.now();
    const failed = (status: number): void => {
        logApiFailure('DELETE', '/api/auth/oidc/link', status, Date.now() - startedAt);
    };
    const result = await oidcUnlinkSdk({ body: { provider }, query: { provider } });
    settleUnlink(result, failed);
}

function registerBadRequestError(problem: AuthFailure['problem']): ApiError {
    if (problem.type === PROBLEM_TYPE.passwordTooShort) {
        return new ApiError('password-too-short', problemText(problem, 'Password is too short.'));
    }
    if (problem.type === PROBLEM_TYPE.invalidUsername) {
        return new ApiError(
            'invalid-username',
            problemText(problem, 'Username may use 3-32 chars: letters, digits, _ . -.'),
        );
    }
    return new ApiError('register-failed', problemText(problem, 'Registration failed.'));
}

function registerError(status: number, problem: AuthFailure['problem']): ApiError {
    if (status === 409 && problem.type === PROBLEM_TYPE.usernameTaken) {
        return new ApiError('username-taken', 'That username is already taken.');
    }
    if (status === 400) {
        return registerBadRequestError(problem);
    }
    if (status === 403) {
        return new ApiError('local-auth-disabled', 'Local accounts are disabled.');
    }
    return new ApiError(
        'register-failed',
        problemText(problem, `Registration failed (HTTP ${status}).`),
    );
}

function settleRegister(result: SdkResult<unknown>, failed: StatusLogger): AuthApiUser {
    if (result.error === undefined && result.data !== undefined) {
        if (!isAuthUser(result.data)) {
            failed(0);
            throw new ApiError('register-failed', 'Registration failed.');
        }
        return result.data;
    }
    const { problem, status } = failureFrom(result, failed);
    failed(status);
    throw registerError(status, problem);
}

// POST /api/auth/register: 201 + user, 409 username_taken, 400 invalid
// input, 403 when local auth is off.
export async function register(input: AuthCredentials): Promise<AuthApiUser> {
    const startedAt = Date.now();
    const failed = (status: number): void => {
        logApiFailure('POST', '/api/auth/register', status, Date.now() - startedAt);
        logAuthOutcome('register', 'error', status);
    };
    const result = await registerSdk({
        body: { password: input.password, username: input.username },
    });
    const user = settleRegister(result, failed);
    logAuthOutcome('register', 'success', 201);
    return user;
}

function retryWait(retryAfter: string | null): string {
    return retryAfter !== null && retryAfter !== ''
        ? `, try again in ${retryAfter}s`
        : ', try again later';
}

function loginError(
    status: number,
    problem: AuthFailure['problem'],
    retryAfter: string | null,
): ApiError {
    if (status === 401) {
        return new ApiError('invalid-credentials', 'Wrong username or password.');
    }
    if (status === 403 && problem.type === PROBLEM_TYPE.accountDisabled) {
        return new ApiError('account-disabled', 'This account is disabled.');
    }
    if (status === 403) {
        return new ApiError('local-auth-disabled', 'Local accounts are disabled.');
    }
    if (status === 429) {
        return new ApiError(
            'too-many-attempts',
            `Too many login attempts${retryWait(retryAfter)}.`,
        );
    }
    return new ApiError('login-failed', problemText(problem, `Login failed (HTTP ${status}).`));
}

function settleLogin(result: SdkResult<unknown>, failed: StatusLogger): AuthApiUser {
    if (result.error === undefined && result.data !== undefined) {
        if (!isAuthUser(result.data)) {
            failed(0);
            throw new ApiError('login-failed', 'Login failed.');
        }
        return result.data;
    }
    const { problem, status } = failureFrom(result, failed);
    failed(status);
    throw loginError(status, problem, result.response?.headers.get('retry-after') ?? null);
}

// POST /api/auth/login: 200 + user, 401 invalid_credentials (unknown user
// and wrong password share one body), 403 account_disabled, 429 with
// Retry-After when the per-IP/per-user throttle trips.
export async function login(input: AuthCredentials): Promise<AuthApiUser> {
    const startedAt = Date.now();
    const failed = (status: number): void => {
        logApiFailure('POST', '/api/auth/login', status, Date.now() - startedAt);
        logAuthOutcome('login', 'error', status);
    };
    const result = await loginSdk({
        body: { password: input.password, username: input.username },
    });
    const user = settleLogin(result, failed);
    logAuthOutcome('login', 'success', 200);
    return user;
}

// GET /api/auth/policy: the password minimum the server enforces for local
// accounts (AUTH__PASSWORD_MIN_LENGTH, never below 8).
export async function getPasswordPolicy(): Promise<number> {
    const result = await policySdk();
    if (result.error === undefined && result.data !== undefined) {
        return result.data.passwordMinLength;
    }
    throw new ApiError('policy-failed', 'Could not load the password rules.');
}

function logoutError(status: number, problem: AuthFailure['problem']): ApiError {
    if (status === 403) {
        return new ApiError('local-auth-disabled', 'Local accounts are disabled.');
    }
    return new ApiError('logout-failed', problemText(problem, `Logout failed (HTTP ${status}).`));
}

function settleLogout(result: SdkResult<unknown>, failed: StatusLogger): void {
    if (result.error === undefined && result.data !== undefined) {
        return;
    }
    const { problem, status } = failureFrom(result, failed);
    failed(status);
    throw logoutError(status, problem);
}

// POST /api/auth/logout: destroys the session, always 200 while local
// auth is on.
export async function logout(): Promise<void> {
    const startedAt = Date.now();
    const failed = (status: number): void => {
        logApiFailure('POST', '/api/auth/logout', status, Date.now() - startedAt);
        logAuthOutcome('logout', 'error', status);
    };
    const result = await logoutSdk();
    settleLogout(result, failed);
    logAuthOutcome('logout', 'success', 200);
}

function isAuthUser(body: unknown): body is AuthApiUser {
    return (
        typeof body === 'object' &&
        body !== null &&
        'uid' in body &&
        'username' in body &&
        'siteRole' in body
    );
}

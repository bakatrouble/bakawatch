// POST /api/account/password (src/auth/account_routes.rs) and GET /api/me
// (src/routes/me.rs), both through the generated SDK.

import { logApiFailure, logAuthOutcome } from '../../telemetry/events'
import { changePassword as changePasswordSdk, me as meSdk } from '../generated'
import { ApiError, type MeResponse } from '../types'
import { errorCode, errorMessage, networkError, serverMessage } from './shared'

// POST /api/account/password request shape (src/auth/account_routes.rs
// PasswordRequest): currentPassword is required only when the account
// already has a password.
export interface PasswordChangeRequest {
  currentPassword?: string
  newPassword: string
}

// GET /api/me shapes (src/routes/me.rs MeResponse + MeUser).
export interface MeApiUser {
  id: string
  username: string
  siteRole: string
}

export interface MeApiResponse {
  user: MeApiUser | null
  loginMethods: string[]
  canCreateRooms: boolean
  canChooseSlug: boolean
}

// POST /api/account/password: 204 on success; the current session
// survives while every other session of the user is revoked.
export async function changePassword(input: PasswordChangeRequest): Promise<void> {
  const startedAt = Date.now()
  const failed = (status: number): void => {
    logApiFailure('POST', '/api/account/password', status, Date.now() - startedAt)
    logAuthOutcome('password-change', 'error', status)
  }
  const result = await changePasswordSdk({
    body: {
      ...(input.currentPassword === undefined ? {} : { currentPassword: input.currentPassword }),
      newPassword: input.newPassword,
    },
  })
  if (result.error === undefined && result.data !== undefined) {
    logAuthOutcome('password-change', 'success', 204)
    return
  }
  if (result.response === undefined) {
    failed(0)
    throw networkError()
  }
  const status = result.response.status
  failed(status)
  const body = result.error
  const code = errorCode(body)
  if (status === 401) {
    throw new ApiError('not-authenticated', 'Log in first.')
  }
  if (status === 400 && code === 'current_password_required') {
    throw new ApiError('current-password-required', 'Current password is required.')
  }
  if (status === 400 && code === 'password_too_short') {
    throw new ApiError('password-too-short', serverMessage(body, 'New password is too short.'))
  }
  if (status === 400) {
    throw new ApiError('password-failed', serverMessage(body, 'Password change failed.'))
  }
  if (status === 403 && code === 'invalid_current_password') {
    throw new ApiError('wrong-password', 'Current password is wrong.')
  }
  if (status === 403) {
    throw new ApiError('local-auth-disabled', 'Local accounts are disabled.')
  }
  throw new ApiError(
    'password-failed',
    serverMessage(body, `Password change failed (HTTP ${status}).`),
  )
}

// GET /api/me, adapted to the shared MeResponse shape.
export async function getMe(): Promise<MeResponse> {
  const startedAt = Date.now()
  const result = await meSdk()
  if (result.error === undefined && result.data !== undefined) {
    const data = result.data
    if (data.user === null || data.user === undefined) {
      return {
        userId: null,
        username: null,
        role: null,
        loginMethods: data.loginMethods,
        hasPassword: false,
        canCreateRooms: data.canCreateRooms,
        canChooseSlug: data.canChooseSlug,
      }
    }
    return {
      userId: data.user.id,
      username: data.user.username,
      role: data.user.siteRole === 'admin' ? 'admin' : 'user',
      // loginMethods lists 'local' exactly when the account has a password.
      loginMethods: data.loginMethods,
      hasPassword: data.loginMethods.includes('local'),
      canCreateRooms: data.canCreateRooms,
      canChooseSlug: data.canChooseSlug,
    }
  }
  if (result.response === undefined) {
    logApiFailure('GET', '/api/me', 0, Date.now() - startedAt)
    throw networkError()
  }
  logApiFailure('GET', '/api/me', result.response.status, Date.now() - startedAt)
  throw new ApiError(
    'me-failed',
    errorMessage(result.error, `Session lookup failed (HTTP ${result.response.status}).`),
  )
}

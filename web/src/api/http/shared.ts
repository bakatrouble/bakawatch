// Shared setup for the generated SDK client (PLAN §3) and the error
// mapping helpers the hand-written wrappers use. Every request goes
// through the generated client with session cookies attached; only the
// AppError translation stays hand-written.

import { client } from '../generated/client.gen';
import { ApiError } from '../types';

// Same-origin by default; override with VITE_API_BASE when the web build
// is served from a different origin than the API.
export const API_BASE = (import.meta.env.VITE_API_BASE as string | undefined) ?? '';

client.setConfig({ baseUrl: API_BASE, credentials: 'same-origin' });

export function networkError(): ApiError {
    return new ApiError('network-error', 'Could not reach the server.');
}

export function errorCode(body: unknown): string {
    if (typeof body === 'object' && body !== null && 'error' in body) {
        const err = (body as { error: unknown }).error;
        if (typeof err === 'string') {
            return err;
        }
    }
    return '';
}

export function serverMessage(body: unknown, fallback: string): string {
    if (typeof body === 'object' && body !== null && 'message' in body) {
        const message = (body as { message: unknown }).message;
        if (typeof message === 'string' && message !== '') {
            return message;
        }
    }
    return errorMessage(body, fallback);
}

export function errorMessage(body: unknown, fallback: string): string {
    if (typeof body === 'object' && body !== null && 'error' in body) {
        const err = (body as { error: unknown }).error;
        if (typeof err === 'string' && err !== '') {
            return err;
        }
    }
    return fallback;
}

// Shared setup for the generated SDK client (PLAN §3). Every request goes
// through the generated client with session cookies attached. Failed
// answers are read through problem.ts (RFC 9457 problem details).

import { client } from '../generated/client.gen';
import { ApiError } from '../types';

// Same-origin by default; override with VITE_API_BASE when the web build
// is served from a different origin than the API.
export const API_BASE = (import.meta.env.VITE_API_BASE as string | undefined) ?? '';

client.setConfig({ baseUrl: API_BASE, credentials: 'same-origin' });

export function networkError(): ApiError {
    return new ApiError('network-error', 'Could not reach the server.');
}

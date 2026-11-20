/**
 * Redaction helpers for browser telemetry (SYNC-101).
 *
 * Pure functions with no browser or OpenTelemetry dependencies so the logic
 * stays unit-testable. The browser pipeline never records:
 *
 * - URL query strings (stripped from fetch URLs and free text)
 * - request/response bodies (never read)
 * - cookies (never read)
 * - localStorage values, including `bakasync.anon.uid` and
 *   `bakasync.anon.secret` (never read)
 * - values keyed `password`, `secret`, `token`, `joinPassword`, `userSecret`
 */

export const REDACTED = '[REDACTED]';

/** Attribute keys whose value must never leave the browser. */
const SENSITIVE_KEY_PATTERN = /(password|secret|token|cookie|auth|session)/i;

/** Matches the query (and fragment) of an absolute http(s) URL in free text. */
const URL_QUERY_PATTERN = /(https?:\/\/[^\s?"'#]+)\?[^#'"\s]*/g;

/** Matches a fragment left over after query stripping. */
const URL_FRAGMENT_PATTERN = /(https?:\/\/[^\s?"'#]+)#[^\s"'\\]*/g;

export function isSensitiveKey(key: string): boolean {
    return SENSITIVE_KEY_PATTERN.test(key);
}

/**
 * Strip the query string and fragment from a URL. Returns the input unchanged
 * when it cannot be parsed as a URL with a query/fragment.
 */
export function stripQuery(rawUrl: string): string {
    const queryIndex = rawUrl.indexOf('?');
    const hashIndex = rawUrl.indexOf('#');
    const cut =
        queryIndex === -1
            ? hashIndex
            : hashIndex === -1
              ? queryIndex
              : Math.min(queryIndex, hashIndex);
    if (cut === -1) {
        return rawUrl;
    }
    return rawUrl.slice(0, cut);
}

/** Strip query strings (and fragments) from URLs embedded in free text. */
export function redactText(text: string): string {
    return text.replace(URL_QUERY_PATTERN, '$1').replace(URL_FRAGMENT_PATTERN, '$1');
}

export function redactAttributeValue(key: string, value: unknown): unknown {
    if (isSensitiveKey(key)) {
        return REDACTED;
    }
    if (typeof value === 'string') {
        return redactText(value);
    }
    return value;
}

/** Redact every entry of a span/log attribute map. Never throws. */
export function sanitizeAttributes(attributes: Record<string, unknown>): Record<string, unknown> {
    const out: Record<string, unknown> = {};
    for (const [key, value] of Object.entries(attributes)) {
        try {
            out[key] = redactAttributeValue(key, value);
        } catch {
            out[key] = REDACTED;
        }
    }
    return out;
}

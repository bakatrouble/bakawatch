// Defensive readers for values arriving off the wire. Each returns the value
// when it has the expected shape, otherwise null (or [] for lists), so a
// malformed field is dropped instead of thrown.

// A plain object; arrays are not records.
export function asRecord(value: unknown): Record<string, unknown> | null {
    return typeof value === 'object' && value !== null && !Array.isArray(value)
        ? (value as Record<string, unknown>)
        : null;
}

export function asString(value: unknown): string | null {
    return typeof value === 'string' ? value : null;
}

export function asFiniteNumber(value: unknown): number | null {
    return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

// The non-empty strings of a wire array; any other entry is dropped.
export function stringList(value: unknown): string[] {
    return Array.isArray(value)
        ? value.filter((entry): entry is string => typeof entry === 'string' && entry !== '')
        : [];
}

// Whether `src` resolves to the same origin as `base` (the page by default).
// An unparseable URL is logged and treated as cross-origin.
export function isSameOriginUrl(src: string, base: string = window.location.href): boolean {
    try {
        return new URL(src, base).origin === new URL(base).origin;
    } catch (error) {
        console.error('isSameOriginUrl: URL did not parse; treated as cross-origin', src, error);
        return false;
    }
}

// Wall-clock instants on the wire are RFC 3339 strings (the server's
// `time::serde::rfc3339`). These helpers turn one into a local presentation;
// unparseable text is shown as received rather than as an epoch.

import { DateTime } from 'luxon';

export function parseInstant(text: string): DateTime | null {
    const instant = DateTime.fromISO(text);
    return instant.isValid ? instant : null;
}

// The local date of an instant (the admin listings).
export function formatInstantDate(text: string): string {
    return parseInstant(text)?.toLocaleString(DateTime.DATE_SHORT) ?? text;
}

// The local date and time of an instant (the room settings).
export function formatInstantLocal(text: string): string {
    return parseInstant(text)?.toLocaleString(DateTime.DATETIME_SHORT_WITH_SECONDS) ?? text;
}

// HH:MM:SS in the local timezone (one action-log row).
export function formatInstantClock(text: string): string {
    return parseInstant(text)?.toFormat('HH:mm:ss') ?? text;
}

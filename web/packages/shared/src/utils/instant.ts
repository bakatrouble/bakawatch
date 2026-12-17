// Wall-clock instants on the wire are RFC 3339 strings (the server's
// `time::serde::rfc3339`). These helpers turn one into a local presentation.
// Unparseable text is logged and shown as received rather than as an epoch.

const DATE_OPTIONS: Intl.DateTimeFormatOptions = {
    day: 'numeric',
    month: 'numeric',
    year: 'numeric',
};

const DATETIME_OPTIONS: Intl.DateTimeFormatOptions = {
    ...DATE_OPTIONS,
    hour: 'numeric',
    minute: '2-digit',
    second: '2-digit',
};

function pad(value: number): string {
    return value.toString().padStart(2, '0');
}

export function parseInstant(text: string): Date | null {
    const millis = Date.parse(text);
    if (Number.isNaN(millis)) {
        console.error('instant: unparseable timestamp, showing it as received', text);
        return null;
    }
    return new Date(millis);
}

// The local date of an instant (the admin listings).
export function formatInstantDate(text: string): string {
    return parseInstant(text)?.toLocaleDateString(undefined, DATE_OPTIONS) ?? text;
}

// The local date and time of an instant (the room settings).
export function formatInstantLocal(text: string): string {
    return parseInstant(text)?.toLocaleString(undefined, DATETIME_OPTIONS) ?? text;
}

// HH:MM:SS in the local timezone (one action-log row).
export function formatInstantClock(text: string): string {
    const instant = parseInstant(text);
    if (instant === null) {
        return text;
    }
    return `${pad(instant.getHours())}:${pad(instant.getMinutes())}:${pad(instant.getSeconds())}`;
}

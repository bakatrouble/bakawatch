// Wall-clock instants on the wire are RFC 3339 strings (the server's
// `time::serde::rfc3339`). These helpers turn one into a local presentation;
// unparseable text is shown as received rather than as an epoch.

export function parseInstant(text: string): Date | null {
    const time = Date.parse(text);
    return Number.isNaN(time) ? null : new Date(time);
}

// The local date of an instant (the admin listings).
export function formatInstantDate(text: string): string {
    return parseInstant(text)?.toLocaleDateString() ?? text;
}

// The local date and time of an instant (the room settings).
export function formatInstantLocal(text: string): string {
    return parseInstant(text)?.toLocaleString() ?? text;
}

// HH:MM:SS in the local timezone (one action-log row).
export function formatInstantClock(text: string): string {
    const date = parseInstant(text);
    if (!date) {
        return text;
    }
    const pad = (n: number): string => n.toString().padStart(2, '0');
    return `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
}

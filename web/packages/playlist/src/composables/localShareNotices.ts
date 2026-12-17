// Notice text of the local-file share: the restore and re-grant states the
// share panel shows. Pure string builders; no state.

function missingHandleNotice(count: number): string {
    return `${count} saved file handle(s) are missing; those files must be shared again.`;
}

export function refreshAccessNotice(candidateCount: number, missingCount: number): string {
    if (candidateCount > 0) {
        return (
            `${candidateCount} local file(s) need access re-granted after reload ` +
            `before this browser can serve them again.`
        );
    }
    if (missingCount > 0) {
        return missingHandleNotice(missingCount);
    }
    return '';
}

export function pendingAccessNotice(remainingCount: number, failedCount: number): string {
    if (remainingCount > 0) {
        return (
            `${remainingCount} local file(s) still need access re-granted ` +
            `before this browser can serve them again.`
        );
    }
    if (failedCount > 0) {
        return missingHandleNotice(failedCount);
    }
    return '';
}

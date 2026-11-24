// Text for the buffering-wait notice: who the room is waiting for, and the
// note left when a wait ended with a viewer dropped at the stall cap. Pure, so
// the wording and the name join are covered without mounting the player.
import type { RoomWait, StallNotice } from './sync';

// Server cap on one stall (WAIT_CAP_MS in crates/realtime/src/room/playback/wait.rs).
export const WAIT_CAP_SEC = 30;
// How long the stopped-waiting note stays on screen after the wait ended.
export const STALL_NOTICE_MS = 8000;

// Names for the given user ids, in order; an unknown id reads as the id.
export function joinNames(userIds: string[], nameOf: (userId: string) => string): string {
    return userIds.map((userId) => nameOf(userId)).join(', ');
}

// "Waiting for <a>, <b>…" while the room holds; null when it does not.
export function waitingText(
    wait: RoomWait | null,
    nameOf: (userId: string) => string,
): string | null {
    if (wait === null || wait.viewers.length === 0) {
        return null;
    }
    return `Waiting for ${joinNames(wait.viewers, nameOf)}…`;
}

// The notice for the player overlay: the wait while the room holds, else the
// stopped-waiting note while its display window is open.
export function waitNoticeText(
    playback: { wait: RoomWait | null; stallNotice: StallNotice | null } | null,
    noticeShown: boolean,
    nameOf: (userId: string) => string,
    nowMs: number,
): string | null {
    const waiting = waitingText(playback?.wait ?? null, nameOf);
    if (waiting !== null || !noticeShown) {
        return waiting;
    }
    return stallNoticeText(playback?.stallNotice ?? null, nowMs, nameOf);
}

// "Stopped waiting for <a> after 30 s" for a stall notice still within its display window.
export function stallNoticeText(
    notice: StallNotice | null,
    nowMs: number,
    nameOf: (userId: string) => string,
): string | null {
    if (notice === null || notice.userIds.length === 0) {
        return null;
    }
    if (nowMs - notice.atMs > STALL_NOTICE_MS) {
        return null;
    }
    return `Stopped waiting for ${joinNames(notice.userIds, nameOf)} after ${WAIT_CAP_SEC} s`;
}

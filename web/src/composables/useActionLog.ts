// Action-log controller (PLAN §2.3, §2.4): the room action log is read from the
// room store, which parses every room:snapshot. A panel mounted after the join
// (for example the Logs tab opened later) therefore shows the current log at
// once, not only the next snapshot. No filters: every room action is listed.
import { computed } from 'vue';
import { useRoomStore } from '../stores/room';
import type { ActionLogEntry } from './actionLogParse';

export type { ActionLogEntry } from './actionLogParse';
export { formatLogTime, parseActionLog, parseActionLogEntry } from './actionLogParse';

export function useActionLog() {
    const room = useRoomStore();
    const entries = computed<ActionLogEntry[]>(() => room.actionLogEntries);
    return { entries, dispose: () => {} };
}

export type ActionLogController = ReturnType<typeof useActionLog>;

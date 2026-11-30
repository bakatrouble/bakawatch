import type { PresenceEntry } from '@bakawatch/api/realtime/wire-types.ts';
import { describe, expect, it } from 'vitest';

import { type ParticipantInfo, buildPresenceUsers } from '../../src/stores/room-presence';

// A presence:batch entry as the server sends it: identity, name and role at the
// top level, the heartbeat nested under `presence`.
function entry(overrides: Partial<Record<string, unknown>> = {}): PresenceEntry {
    const base = {
        connectedAt: 2000,
        presence: {
            currentTimeMs: 0,
            error: null,
            loading: false,
            paused: true,
            preferences: {},
            updatedAt: 5000,
        },
        role: 'guest',
        userId: 'user-late',
        username: 'quiet-otter',
    };
    return { ...base, ...overrides } as unknown as PresenceEntry;
}

describe('buildPresenceUsers', () => {
    it('names a viewer from the batch entry when the snapshot never listed them', () => {
        const users = buildPresenceUsers([entry()], new Map() as ParticipantInfo, null);

        expect(users[0]?.name).toBe('quiet-otter');
        expect(users[0]?.name).not.toBe('user-late');
        expect(users[0]?.role).toBe('guest');
    });

    it('prefers the batch name over a stale snapshot name', () => {
        const info: ParticipantInfo = new Map([['user-late', { name: 'old-name', role: 'guest' }]]);

        const users = buildPresenceUsers([entry({ username: 'new-name' })], info, null);

        expect(users[0]?.name).toBe('new-name');
    });

    it('uses the snapshot name when the batch entry has none', () => {
        const info: ParticipantInfo = new Map([
            ['user-late', { name: 'snapshot-name', role: 'cohost' }],
        ]);

        const users = buildPresenceUsers([entry({ username: null })], info, null);

        expect(users[0]?.name).toBe('snapshot-name');
    });

    it('falls back to the user id only when no name is known anywhere', () => {
        const users = buildPresenceUsers([entry({ username: null })], new Map(), null);

        expect(users[0]?.name).toBe('user-late');
    });

    it('treats a zero updatedAt as unknown rather than ancient', () => {
        const zero = entry({
            presence: { currentTimeMs: 0, error: null, loading: false, paused: true, updatedAt: 0 },
        });

        const users = buildPresenceUsers([zero], new Map(), 'user-late');

        expect(users[0]?.updatedAt).toBeNull();
        expect(users[0]?.isSelf).toBe(true);
    });

    it('keeps the server clock of a heartbeat that has one', () => {
        const users = buildPresenceUsers([entry()], new Map(), null);

        expect(users[0]?.updatedAt).toBe(5000);
    });
});

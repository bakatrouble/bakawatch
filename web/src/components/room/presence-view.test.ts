import { describe, expect, it } from 'vitest';
import type { PresenceUser } from '../../composables/useRoomFeed';
import { presenceActions, roleLabel, tooltipText } from './presence-view';

function viewer(overrides: Partial<PresenceUser>): PresenceUser {
    return {
        userId: 'u',
        name: 'Ana',
        positionMs: 0,
        paused: false,
        loading: false,
        error: null,
        role: 'guest',
        isSelf: false,
        updatedAt: null,
        ...overrides,
    };
}

describe('presenceActions', () => {
    it('gives the owner a role change and kick on guests and moderators', () => {
        expect(presenceActions(viewer({ role: 'guest' }), 'owner')).toEqual({
            changeRole: true,
            kick: true,
        });
        expect(presenceActions(viewer({ role: 'moderator' }), 'owner')).toEqual({
            changeRole: true,
            kick: true,
        });
    });

    it('lets the owner change another owner role but not kick them', () => {
        expect(presenceActions(viewer({ role: 'owner' }), 'owner')).toEqual({
            changeRole: true,
            kick: false,
        });
    });

    it('lets a moderator kick guests only', () => {
        expect(presenceActions(viewer({ role: 'guest' }), 'moderator')).toEqual({
            changeRole: false,
            kick: true,
        });
        expect(presenceActions(viewer({ role: 'moderator' }), 'moderator')).toEqual({
            changeRole: false,
            kick: false,
        });
        expect(presenceActions(viewer({ role: 'owner' }), 'moderator')).toEqual({
            changeRole: false,
            kick: false,
        });
        expect(presenceActions(viewer({ role: null }), 'moderator')).toEqual({
            changeRole: false,
            kick: false,
        });
    });

    it('gives a guest no actions on anyone', () => {
        for (const role of ['guest', 'moderator', 'owner', null] as const) {
            expect(presenceActions(viewer({ role }), 'guest')).toEqual({
                changeRole: false,
                kick: false,
            });
        }
    });

    it('never offers actions on the viewer own entry', () => {
        expect(presenceActions(viewer({ isSelf: true, role: 'guest' }), 'owner')).toEqual({
            changeRole: false,
            kick: false,
        });
        expect(presenceActions(viewer({ isSelf: true, role: 'guest' }), 'moderator')).toEqual({
            changeRole: false,
            kick: false,
        });
    });

    it('gives no actions while the clicker role is unknown', () => {
        expect(presenceActions(viewer({ role: 'guest' }), null)).toEqual({
            changeRole: false,
            kick: false,
        });
    });
});

describe('presence labels', () => {
    it('names a missing role as a viewer', () => {
        expect(roleLabel(null)).toBe('Viewer');
        expect(roleLabel('moderator')).toBe('Moderator');
    });

    it('puts the error text on the tooltip', () => {
        const text = tooltipText(viewer({ error: 'stream stalled', paused: true }));
        expect(text).toBe('Ana · Guest · Error · stream stalled');
    });
});

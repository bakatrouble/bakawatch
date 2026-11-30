import { describe, expect, it } from 'vitest';

import { presenceActions, roleLabel, tooltipText } from '../../src/components/presence-view';
import type { PresenceUser } from '../../src/composables/useRoomFeed';

function viewer(overrides: Partial<PresenceUser>): PresenceUser {
    return {
        error: null,
        isSelf: false,
        loading: false,
        name: 'Ana',
        paused: false,
        positionMs: 0,
        role: 'guest',
        updatedAt: null,
        userId: 'u',
        ...overrides,
    };
}

describe('presenceActions', () => {
    it('gives the owner a role change and kick on guests and co-hosts', () => {
        expect(presenceActions(viewer({ role: 'guest' }), 'owner')).toEqual({
            changeRole: true,
            kick: true,
        });
        expect(presenceActions(viewer({ role: 'cohost' }), 'owner')).toEqual({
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

    it('gives a co-host no role or kick actions on anyone', () => {
        for (const role of ['guest', 'cohost', 'owner', null] as const) {
            expect(presenceActions(viewer({ role }), 'cohost')).toEqual({
                changeRole: false,
                kick: false,
            });
        }
    });

    it('gives a guest no actions on anyone', () => {
        for (const role of ['guest', 'cohost', 'owner', null] as const) {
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
        expect(presenceActions(viewer({ isSelf: true, role: 'guest' }), 'cohost')).toEqual({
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
        expect(roleLabel('cohost')).toBe('Co-host');
    });

    it('puts the error text on the tooltip', () => {
        const text = tooltipText(viewer({ error: 'stream stalled', paused: true }));
        expect(text).toBe('Ana · Guest · Error · stream stalled');
    });
});

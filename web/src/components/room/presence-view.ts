// View helpers for the viewer list: labels, the role colour, and which
// moderation actions the viewer may take on one entry. Pure, so the menu
// rules are covered by unit tests without mounting the list.
import type { PresenceUser } from '../../composables/useRoomFeed';

interface PresenceActions {
    // Set the target to owner, moderator or guest (owner only).
    changeRole: boolean;
    // Remove the target from the room.
    kick: boolean;
}

const NO_ACTIONS: PresenceActions = { changeRole: false, kick: false };

// Owner: any entry but their own; the role change covers all three roles
// (the server refuses demoting the last owner). Kick on everyone but owners.
// Moderator: kick guests only. Everyone else, and every entry for guests,
// gets nothing.
export function presenceActions(
    user: Pick<PresenceUser, 'isSelf' | 'role'>,
    viewerRole: string | null,
): PresenceActions {
    if (user.isSelf || viewerRole === null) {
        return NO_ACTIONS;
    }
    if (viewerRole === 'owner') {
        return {
            changeRole: true,
            kick: user.role !== 'owner',
        };
    }
    if (viewerRole === 'moderator') {
        return { changeRole: false, kick: user.role === 'guest' };
    }
    return NO_ACTIONS;
}

export function roleLabel(role: string | null): string {
    if (!role) {
        return 'Viewer';
    }
    return role.charAt(0).toUpperCase() + role.slice(1);
}

// Owner red, moderator orange (the app's primary), everyone else neutral.
export function roleClass(role: string | null): string {
    if (role === 'owner') {
        return 'bg-destructive';
    }
    if (role === 'moderator') {
        return 'bg-primary';
    }
    return 'bg-muted-foreground';
}

export function stateLabel(user: PresenceUser): string {
    if (user.error) {
        return 'Error';
    }
    if (user.loading) {
        return 'Buffering';
    }
    return user.paused ? 'Paused' : 'Playing';
}

// Full name, role and state; an error adds its text.
export function tooltipText(user: PresenceUser): string {
    const parts = [user.name, roleLabel(user.role), stateLabel(user)];
    if (user.error) {
        parts.push(user.error);
    }
    return parts.join(' · ');
}

import { describe, expect, it, vi } from 'vitest';
import { nextTick, ref } from 'vue';
import type { SponsorPlaybackView } from '../player/sponsorblock';
import { useSponsorBlockToasts } from './useSponsorBlockToasts';

const SKIPPING_ID = 'sponsorblock-skipping';
const SKIPPED_ID = 'sponsorblock-skipped';
const SKIPPED_MS = 8000;

const added: Array<Record<string, unknown>> = [];
const removed: unknown[] = [];

vi.mock('@nuxt/ui/composables', () => ({
    useToast: () => ({
        add: (toast: Record<string, unknown>) => {
            added.push(toast);
        },
        remove: (id: unknown) => {
            removed.push(id);
        },
    }),
}));

function pending(startSec: number, category = 'sponsor'): SponsorPlaybackView {
    return {
        itemId: 'item-1',
        pending: { startSec, endSec: startSec + 10, category, atMs: null },
        lastSkip: null,
    };
}

function skipped(atMs: number, category = 'sponsor'): SponsorPlaybackView {
    return {
        itemId: 'item-1',
        pending: null,
        lastSkip: { startSec: 10, endSec: 20, category, atMs },
    };
}

function setup(canControl: boolean, initial: SponsorPlaybackView | null = null) {
    added.length = 0;
    removed.length = 0;
    const sent: string[] = [];
    const sponsor = ref<SponsorPlaybackView | null>(initial);
    useSponsorBlockToasts({
        sponsor,
        canControl: () => canControl,
        send: (type) => sent.push(type),
    });
    return { sponsor, sent };
}

describe('useSponsorBlockToasts', () => {
    it('shows the in-progress toast with Cancel for an owner or moderator', async () => {
        const { sponsor, sent } = setup(true);
        sponsor.value = pending(10);
        await nextTick();
        await Promise.resolve();
        const toast = added.at(-1) as {
            id: string;
            title: string;
            duration: number;
            actions: Array<{ label: string; onClick: () => void }>;
        };
        expect(toast.id).toBe(SKIPPING_ID);
        expect(toast.title).toBe('Skipping sponsor…');
        expect(toast.duration).toBe(0);
        expect(toast.actions.map((action) => action.label)).toEqual(['Cancel']);
        toast.actions[0]?.onClick();
        expect(sent).toEqual(['sponsorblock:cancel']);
    });

    it('shows the in-progress toast without actions for a guest', async () => {
        const { sponsor } = setup(false);
        sponsor.value = pending(10, 'selfpromo');
        await nextTick();
        const toast = added.at(-1) as { title: string; actions: unknown[] };
        expect(toast.title).toBe('Skipping self-promo…');
        expect(toast.actions).toEqual([]);
    });

    it('removes the in-progress toast when the pending skip clears', async () => {
        const { sponsor } = setup(true);
        sponsor.value = pending(10);
        await nextTick();
        sponsor.value = null;
        await nextTick();
        expect(removed).toContain(SKIPPING_ID);
    });

    it('replaces the in-progress toast with the skipped one when the skip lands', async () => {
        const { sponsor } = setup(true);
        sponsor.value = pending(10);
        await nextTick();
        sponsor.value = skipped(1000);
        await nextTick();
        expect(removed).toContain(SKIPPING_ID);
        expect(added.at(-1)).toMatchObject({ id: SKIPPED_ID, title: 'Skipped sponsor' });
    });

    it('announces a new skip with Undo, for 8 s', async () => {
        const { sponsor, sent } = setup(true, null);
        sponsor.value = skipped(1000);
        await nextTick();
        const toast = added.at(-1) as {
            id: string;
            title: string;
            duration: number;
            actions: Array<{ label: string; onClick: () => void }>;
        };
        expect(toast.id).toBe(SKIPPED_ID);
        expect(toast.title).toBe('Skipped sponsor');
        expect(toast.duration).toBe(SKIPPED_MS);
        toast.actions[0]?.onClick();
        expect(sent).toEqual(['sponsorblock:undo']);
    });

    it('does not replay an old skip when the room is first seen', async () => {
        const { sponsor } = setup(true, skipped(1000));
        expect(added.filter((toast) => toast.id === SKIPPED_ID)).toEqual([]);
        sponsor.value = skipped(2000);
        await nextTick();
        expect(added.filter((toast) => toast.id === SKIPPED_ID)).toHaveLength(1);
    });

    it('announces the same skip once, not again on later updates', async () => {
        const { sponsor } = setup(true, null);
        sponsor.value = skipped(1000);
        await nextTick();
        sponsor.value = skipped(1000);
        await nextTick();
        expect(added.filter((toast) => toast.id === SKIPPED_ID)).toHaveLength(1);
    });

    it('guests see the skipped toast without Undo', async () => {
        const { sponsor } = setup(false, null);
        sponsor.value = skipped(1000, 'intro');
        await nextTick();
        const toast = added.at(-1) as { title: string; actions: unknown[] };
        expect(toast.title).toBe('Skipped intro');
        expect(toast.actions).toEqual([]);
    });
});

import type { SponsorPlaybackView } from '@bakawatch/player/sponsorblock.ts';
import { describe, expect, it, vi } from 'vitest';
import { nextTick, ref } from 'vue';

import { useSponsorBlockToasts } from '../../src/composables/useSponsorBlockToasts';

const SKIPPING_ID = 'sponsorblock-skipping';
const SKIPPED_ID = 'sponsorblock-skipped';
const SKIPPED_MS = 8000;

const added: Record<string, unknown>[] = [];
const removed: unknown[] = [];

// Records each toast call as a flat object (title plus options) and each dismiss by id.
vi.mock('vue-sonner', () => ({
    toast: Object.assign(
        (title: string, data: Record<string, unknown> = {}) => {
            added.push({ title, ...data });
            return data.id as string;
        },
        {
            dismiss: (id: unknown) => {
                removed.push(id);
            },
        },
    ),
}));

function pending(startSec: number, category = 'sponsor'): SponsorPlaybackView {
    return {
        itemId: 'item-1',
        lastSkip: null,
        pending: { atMs: null, category, endSec: startSec + 10, startSec },
    };
}

function skipped(atMs: number, category = 'sponsor'): SponsorPlaybackView {
    return {
        itemId: 'item-1',
        lastSkip: { atMs, category, endSec: 20, startSec: 10 },
        pending: null,
    };
}

function setup(canControl: boolean, initial: SponsorPlaybackView | null = null) {
    added.length = 0;
    removed.length = 0;
    const sent: string[] = [];
    const sponsor = ref<SponsorPlaybackView | null>(initial);
    useSponsorBlockToasts({
        canControl: () => canControl,
        send: (type) => sent.push(type),
        sponsor,
    });
    return { sent, sponsor };
}

interface ToastRecord {
    action?: { label: string; onClick: () => void };
    closeButton: boolean;
    duration: number;
    id: string;
    title: string;
}

function lastToast(): ToastRecord {
    return added.at(-1) as unknown as ToastRecord;
}

function expectSkippingToast(): void {
    const toast = lastToast();
    expect(toast.id).toBe(SKIPPING_ID);
    expect(toast.title).toBe('Skipping sponsor...');
    expect(toast.duration).toBe(Infinity);
    expect(toast.closeButton).toBe(false);
    expect(toast.action?.label).toBe('Cancel');
    toast.action?.onClick();
}

describe('useSponsorBlockToasts', () => {
    it('shows the in-progress toast with Cancel for an owner or co-host', async () => {
        const { sponsor, sent } = setup(true);
        sponsor.value = pending(10);
        await nextTick();
        await Promise.resolve();
        expectSkippingToast();
        expect(sent).toEqual(['sponsorblock:cancel']);
    });

    it('shows the in-progress toast without actions for a guest', async () => {
        const { sponsor } = setup(false);
        sponsor.value = pending(10, 'selfpromo');
        await nextTick();
        const toast = added.at(-1) as { title: string; action?: unknown };
        expect(toast.title).toBe('Skipping self-promo...');
        expect(toast.action).toBeUndefined();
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
            action?: { label: string; onClick: () => void };
        };
        expect(toast.id).toBe(SKIPPED_ID);
        expect(toast.title).toBe('Skipped sponsor');
        expect(toast.duration).toBe(SKIPPED_MS);
        expect(toast.action?.label).toBe('Undo');
        toast.action?.onClick();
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
        const toast = added.at(-1) as { title: string; action?: unknown };
        expect(toast.title).toBe('Skipped intro');
        expect(toast.action).toBeUndefined();
    });
});

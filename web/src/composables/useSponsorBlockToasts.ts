// SponsorBlock toasts (SYNC-259): an in-progress "Skipping sponsor…" toast with
// Cancel while the room waits out the grace before a skip, and a "Skipped
// sponsor" toast with Undo after it. Everyone sees both; only owners and
// moderators get the actions. All toast code for SponsorBlock lives here, on
// Nuxt UI's useToast, so the shared in-progress toast helper can replace it.
import { useToast } from '@nuxt/ui/composables';
import { type Ref, watch } from 'vue';
import { type SponsorPlaybackView, sponsorCategoryLabel } from '../player/sponsorblock';
import type { SponsorCommandType } from './useRoomPlayback';

export const SPONSOR_SKIPPING_TOAST_ID = 'sponsorblock-skipping';
export const SPONSOR_SKIPPED_TOAST_ID = 'sponsorblock-skipped';
// How long the "Skipped" toast stays up for its Undo action.
export const SPONSOR_SKIPPED_TOAST_MS = 8000;

export interface SponsorToastOptions {
    // The room's skip state (`sponsor` in the store); null when nothing is pending or skipped.
    sponsor: Readonly<Ref<SponsorPlaybackView | null>>;
    // Owner or moderator: gets the Cancel and Undo actions.
    canControl: () => boolean;
    send: (type: SponsorCommandType) => void;
}

export function useSponsorBlockToasts(options: SponsorToastOptions): void {
    const toast = useToast();
    // Start (seconds) of the segment the in-progress toast is showing.
    let skippingStart: number | null = null;
    // Server time of the last skip already announced; the first view only
    // primes it, so joining a room does not replay an old skip.
    let announcedSkipAt: number | null | undefined;

    function actionsFor(type: SponsorCommandType, label: string) {
        if (!options.canControl()) {
            return [];
        }
        return [
            {
                label,
                color: 'neutral' as const,
                variant: 'outline' as const,
                size: 'xs' as const,
                onClick: () => options.send(type),
            },
        ];
    }

    function showSkipping(category: string, startSec: number): void {
        toast.add({
            id: SPONSOR_SKIPPING_TOAST_ID,
            title: `Skipping ${sponsorCategoryLabel(category).toLowerCase()}…`,
            duration: 0,
            close: false,
            actions: actionsFor('sponsorblock:cancel', 'Cancel'),
        });
        skippingStart = startSec;
    }

    function hideSkipping(): void {
        if (skippingStart !== null) {
            toast.remove(SPONSOR_SKIPPING_TOAST_ID);
            skippingStart = null;
        }
    }

    function onSponsor(view: SponsorPlaybackView | null): void {
        const pending = view?.pending ?? null;
        if (pending && pending.startSec !== skippingStart) {
            showSkipping(pending.category, pending.startSec);
        } else if (!pending) {
            hideSkipping();
        }

        const last = view?.lastSkip ?? null;
        const lastAt = last?.atMs ?? null;
        if (announcedSkipAt === undefined) {
            announcedSkipAt = lastAt;
            return;
        }
        if (last && lastAt !== null && lastAt !== announcedSkipAt) {
            announcedSkipAt = lastAt;
            hideSkipping();
            toast.add({
                id: SPONSOR_SKIPPED_TOAST_ID,
                title: `Skipped ${sponsorCategoryLabel(last.category).toLowerCase()}`,
                duration: SPONSOR_SKIPPED_TOAST_MS,
                actions: actionsFor('sponsorblock:undo', 'Undo'),
            });
        }
    }

    watch(options.sponsor, onSponsor, { immediate: true });
}

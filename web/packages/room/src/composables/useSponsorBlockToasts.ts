// SponsorBlock toasts: an in-progress "Skipping sponsor..." toast with
// Cancel while the room waits out the grace before a skip, and a "Skipped
// sponsor" toast with Undo after it. Everyone sees both; only owners and
// co-hosts get the actions. All toast code for SponsorBlock lives here, on
// vue-sonner's toast, so the shared in-progress toast helper stays separate.

import { type SponsorPlaybackView, sponsorCategoryLabel } from '@bakawatch/player/sponsorblock.ts';
import { type Ref, watch } from 'vue';
import { type Action, toast } from 'vue-sonner';

import type { SponsorCommandType } from './useRoomPlayback';

const SPONSOR_SKIPPING_TOAST_ID = 'sponsorblock-skipping';
const SPONSOR_SKIPPED_TOAST_ID = 'sponsorblock-skipped';
// How long the "Skipped" toast stays up for its Undo action.
const SPONSOR_SKIPPED_TOAST_MS = 8000;

interface SponsorToastOptions {
    // The room's skip state (`sponsor` in the store); null when nothing is pending or skipped.
    sponsor: Readonly<Ref<SponsorPlaybackView | null>>;
    // Owner or co-host: gets the Cancel and Undo actions.
    canControl: () => boolean;
    send: (type: SponsorCommandType) => void;
}

export function useSponsorBlockToasts(options: SponsorToastOptions): void {
    // Start (seconds) of the segment the in-progress toast is showing.
    let skippingStart: number | null = null;
    // Server time of the last skip already announced; the first view only
    // primes it, so joining a room does not replay an old skip.
    let announcedSkipAt: number | null | undefined = undefined;

    // sonner shows one action per toast; guests get none.
    function actionFor(type: SponsorCommandType, label: string): Action | undefined {
        if (!options.canControl()) {
            return undefined;
        }
        return { label, onClick: () => options.send(type) };
    }

    function showSkipping(category: string, startSec: number): void {
        toast(`Skipping ${sponsorCategoryLabel(category).toLowerCase()}...`, {
            action: actionFor('sponsorblock:cancel', 'Cancel'),
            closeButton: false,
            duration: Infinity,
            id: SPONSOR_SKIPPING_TOAST_ID,
        });
        skippingStart = startSec;
    }

    function hideSkipping(): void {
        if (skippingStart !== null) {
            toast.dismiss(SPONSOR_SKIPPING_TOAST_ID);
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

        noteLastSkip(view);
    }

    function noteLastSkip(view: SponsorPlaybackView | null): void {
        const last = view?.lastSkip ?? null;
        const lastAt = last?.atMs ?? null;
        if (announcedSkipAt === undefined) {
            announcedSkipAt = lastAt;
            return;
        }
        if (last && lastAt !== null && lastAt !== announcedSkipAt) {
            announcedSkipAt = lastAt;
            hideSkipping();
            toast(`Skipped ${sponsorCategoryLabel(last.category).toLowerCase()}`, {
                action: actionFor('sponsorblock:undo', 'Undo'),
                duration: SPONSOR_SKIPPED_TOAST_MS,
                id: SPONSOR_SKIPPED_TOAST_ID,
            });
        }
    }

    watch(options.sponsor, onSponsor, { immediate: true });
}

// What the room stage shows while its current item has no playable source yet:
// a spinner with a short state text, or nothing when there is nothing to wait for.
export interface StageItemState {
    ingestStatus: string;
    sourceUrl: string;
    playableUrl: string;
}

export interface StageWait {
    spinner: boolean;
    text: string | null;
}

export function stageWait(item: StageItemState | null): StageWait {
    if (item === null || item.ingestStatus === 'error') {
        return { spinner: false, text: null };
    }
    if (item.ingestStatus === 'resolving') {
        return { spinner: true, text: 'Resolving…' };
    }
    // A local file has no original and no playable URL until the owner's copy is ready.
    if (item.sourceUrl === '' && item.playableUrl === '') {
        return { spinner: true, text: "Waiting for the owner's file…" };
    }
    return { spinner: true, text: 'Preparing…' };
}

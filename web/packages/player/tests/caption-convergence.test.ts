// The caption convergence rules: the engine's showing track follows the app's caption choice; a
// track the app does not manage is never switched off.
import { describe, expect, it, vi } from 'vitest';

import { type CaptionState, convergeCaptionSelection } from '../src/caption-convergence';

interface FakeTrack {
    id: string;
    kind: string;
    label: string;
    mode: string;
}

function fakeState(tracks: FakeTrack[]) {
    const selectSubtitlesTrack = vi.fn();
    const state = { selectSubtitlesTrack, textTrackList: tracks } as unknown as CaptionState;
    return { selectSubtitlesTrack, state };
}

const EN: FakeTrack = { id: 'en', kind: 'subtitles', label: 'English', mode: 'disabled' };
const FR: FakeTrack = { id: 'fr', kind: 'subtitles', label: 'French', mode: 'disabled' };
const MANAGED = new Set(['English', 'French']);

describe('convergeCaptionSelection', () => {
    it('picks the wanted track when none is showing', () => {
        const { selectSubtitlesTrack, state } = fakeState([EN, FR]);
        convergeCaptionSelection(state, MANAGED, 'French');
        expect(selectSubtitlesTrack).toHaveBeenCalledWith('fr');
    });

    it('clears the managed track when the choice is off', () => {
        const { selectSubtitlesTrack, state } = fakeState([{ ...EN, mode: 'showing' }, FR]);
        convergeCaptionSelection(state, MANAGED, null);
        expect(selectSubtitlesTrack).toHaveBeenCalledWith(null);
    });

    it('replaces a showing track with the wanted one', () => {
        const { selectSubtitlesTrack, state } = fakeState([{ ...EN, mode: 'showing' }, FR]);
        convergeCaptionSelection(state, MANAGED, 'French');
        expect(selectSubtitlesTrack).toHaveBeenCalledWith('fr');
    });

    it('does nothing when the showing track already matches', () => {
        const { selectSubtitlesTrack, state } = fakeState([{ ...EN, mode: 'showing' }, FR]);
        convergeCaptionSelection(state, MANAGED, 'English');
        expect(selectSubtitlesTrack).not.toHaveBeenCalled();
    });

    it('waits when the wanted track has no engine entry yet', () => {
        const { selectSubtitlesTrack, state } = fakeState([EN]);
        convergeCaptionSelection(state, MANAGED, 'Japanese');
        expect(selectSubtitlesTrack).not.toHaveBeenCalled();
    });

    it('leaves a showing track the app does not manage alone', () => {
        const inManifest = { id: 'x', kind: 'subtitles', label: 'Commentary', mode: 'showing' };
        const { selectSubtitlesTrack, state } = fakeState([inManifest, EN]);
        convergeCaptionSelection(state, MANAGED, null);
        expect(selectSubtitlesTrack).not.toHaveBeenCalled();
    });

    it('ignores tracks that are neither captions nor subtitles', () => {
        const meta = { id: 'm', kind: 'metadata', label: 'English', mode: 'showing' };
        const { selectSubtitlesTrack, state } = fakeState([meta, EN]);
        convergeCaptionSelection(state, MANAGED, 'English');
        expect(selectSubtitlesTrack).toHaveBeenCalledWith('en');
    });
});

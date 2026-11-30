// List facades behind the youtube-media element's videoRenditions and
// textTracks: iterable, indexable EventTargets with
// stable identity across polls, so the player store keeps its listeners.
// Mode/index writes forward to the provider through the onSelect callbacks;
// list refreshes apply silently. No DOM here (EventTarget only), so the
// mapping stays unit-testable in the node test env.
import {
    type YoutubeCaptionSnapshot,
    type YoutubeQualitySnapshot,
    qualityHeightFor,
} from './youtube-media-state';

interface YoutubeRendition {
    id: string;
    width?: number;
    height?: number;
    selected: boolean;
    active: boolean;
}

function sameMembership(prevIds: string[], nextIds: string[]): boolean {
    return prevIds.length !== nextIds.length || prevIds.some((id, at) => id !== nextIds[at]);
}

// Rendition list behind media.videoRenditions: iterable, indexable, with a
// writable selectedIndex (-1 is automatic). Mutations dispatch the list
// events the quality feature listens for.
export class YoutubeVideoRenditionList extends EventTarget {
    private items: YoutubeRendition[] = [];
    private onSelect: (id: string | null) => void;

    constructor(onSelect: (id: string | null) => void) {
        super();
        this.onSelect = onSelect;
    }

    get length(): number {
        return this.items.length;
    }

    [Symbol.iterator](): Iterator<YoutubeRendition> {
        return this.items[Symbol.iterator]();
    }

    getRenditionById(id: string): YoutubeRendition | null {
        return this.items.find((item) => item.id === id) ?? null;
    }

    get selectedIndex(): number {
        return this.items.findIndex((item) => item.selected);
    }

    set selectedIndex(index: number) {
        if (index === -1) {
            this.onSelect(null);
            this.setSelected(null);
            return;
        }
        const item = this.items[index];
        if (!item) {
            return;
        }
        this.onSelect(item.id);
        this.setSelected(item.id);
    }

    private setSelected(id: string | null): void {
        let changed = false;
        for (const item of this.items) {
            const selected = item.id === id;
            if (item.selected !== selected) {
                item.selected = selected;
                changed = true;
            }
        }
        if (changed) {
            this.dispatchEvent(new Event('change'));
        }
    }

    replace(levels: YoutubeQualitySnapshot[], selected: string | null): void {
        const active = selected;
        const prevIds = this.items.map((item) => item.id);
        const nextIds = levels.map((level) => level.id);
        const membershipChanged = sameMembership(prevIds, nextIds);
        const prevActive = this.items.find((item) => item.active)?.id ?? null;
        this.items = levels.map((level) => this.toRendition(level, selected, active));
        this.syncIndices();
        this.dispatchReplaceEvents(membershipChanged, prevActive, active);
    }

    private toRendition(
        level: YoutubeQualitySnapshot,
        selected: string | null,
        active: string | null,
    ): YoutubeRendition {
        const height = level.height ?? qualityHeightFor(level.id);
        return {
            active: level.id === active,
            id: level.id,
            selected: level.id === selected,
            ...(height !== null && height > 0
                ? { height, width: Math.round((height * 16) / 9) }
                : {}),
        };
    }

    private dispatchReplaceEvents(
        membershipChanged: boolean,
        prevActive: string | null,
        active: string | null,
    ): void {
        if (membershipChanged) {
            this.dispatchEvent(new Event('addtrack'));
            this.dispatchEvent(new Event('removetrack'));
        }
        if (membershipChanged || prevActive !== active) {
            this.dispatchEvent(new Event('activechange'));
        }
        this.dispatchEvent(new Event('change'));
    }

    private syncIndices(): void {
        const record = this as unknown as Record<number, YoutubeRendition>;
        for (const key of Object.keys(this)) {
            if (/^\d+$/.test(key)) {
                delete record[Number(key)];
            }
        }
        this.items.forEach((item, at) => {
            record[at] = item;
        });
    }
}

// One YouTube caption track. Mode writes go to the provider through
// onMode; list refreshes set the mode silently.
class YoutubeCaptionTrack {
    readonly kind = 'captions';
    readonly label: string;
    readonly language: string;
    readonly id: string;
    readonly cues = null;
    private modeState: 'disabled' | 'showing' = 'disabled';
    private onMode: (track: YoutubeCaptionTrack) => void;

    constructor(code: string, name: string, onMode: (track: YoutubeCaptionTrack) => void) {
        this.language = code;
        this.label = name;
        this.id = `yt-caption:${code}`;
        this.onMode = onMode;
    }

    get mode(): 'disabled' | 'showing' {
        return this.modeState;
    }

    set mode(next: 'disabled' | 'showing') {
        if (this.modeState === next) {
            return;
        }
        this.modeState = next;
        this.onMode(this);
    }

    setModeSilent(next: 'disabled' | 'showing'): void {
        this.modeState = next;
    }
}

// Track list behind media.textTracks: iterable, indexable, stable identity
// across polls so the text-track feature keeps its listeners.
export class YoutubeCaptionTrackList extends EventTarget {
    private items: YoutubeCaptionTrack[] = [];
    private selected: string | null = null;
    private onSelect: (code: string | null) => void;

    constructor(onSelect: (code: string | null) => void) {
        super();
        this.onSelect = onSelect;
        this.onTrackMode = this.onTrackMode.bind(this);
    }

    get length(): number {
        return this.items.length;
    }

    [Symbol.iterator](): Iterator<YoutubeCaptionTrack> {
        return this.items[Symbol.iterator]();
    }

    getTrackById(id: string): YoutubeCaptionTrack | null {
        return this.items.find((item) => item.id === id) ?? null;
    }

    private onTrackMode(track: YoutubeCaptionTrack): void {
        if (track.mode === 'showing') {
            this.selected = track.language;
            this.onSelect(track.language);
        } else if (this.selected === track.language) {
            this.selected = null;
            this.onSelect(null);
        }
        this.dispatchEvent(new Event('change'));
    }

    replace(tracks: YoutubeCaptionSnapshot[], selected: string | null): void {
        const prevIds = this.items.map((item) => item.id);
        const nextIds = tracks.map((track) => `yt-caption:${track.code}`);
        const membershipChanged = sameMembership(prevIds, nextIds);
        const selectionChanged = this.selected !== selected;
        this.items = tracks.map((track) => this.createTrack(track, selected));
        this.selected = selected;
        this.syncIndices();
        this.dispatchReplaceEvents(membershipChanged, selectionChanged);
    }

    private createTrack(
        track: YoutubeCaptionSnapshot,
        selected: string | null,
    ): YoutubeCaptionTrack {
        const entry = new YoutubeCaptionTrack(track.code, track.name, this.onTrackMode);
        entry.setModeSilent(track.code === selected ? 'showing' : 'disabled');
        return entry;
    }

    private dispatchReplaceEvents(membershipChanged: boolean, selectionChanged: boolean): void {
        if (membershipChanged) {
            this.dispatchEvent(new Event('addtrack'));
            this.dispatchEvent(new Event('removetrack'));
        }
        if (membershipChanged || selectionChanged) {
            this.dispatchEvent(new Event('change'));
        }
    }

    private syncIndices(): void {
        const record = this as unknown as Record<number, YoutubeCaptionTrack>;
        for (const key of Object.keys(this)) {
            if (/^\d+$/.test(key)) {
                delete record[Number(key)];
            }
        }
        this.items.forEach((item, at) => {
            record[at] = item;
        });
    }
}

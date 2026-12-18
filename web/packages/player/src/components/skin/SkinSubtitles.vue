// Vue-rendered subtitle overlay: reads the active cues of the media element's showing //
caption/subtitle tracks and draws them centred above the control bar. Words whose WebVTT timing //
tag has not been reached yet are greyed out (karaoke reveal). The native drawing is hidden //
(video::cue in style.css and the shadow-root copy below); track selection still flows through // the
player store (usePlayerSkin.selectTextTrack), this component only mirrors.
<script setup lang="ts">
import { guarded } from '@bakawatch/shared/utils/guard.ts';
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';

import { ensureFurigana } from '../../furigana';
import { mediaElementIn } from '../../media-element';
import { captionsHidden, secondaryCaptionLabel } from '../../second-caption';
import { subtitleOverlayStyle, subtitleStyle } from '../../subtitle-style';
import { type KaraokeWord, karaokeLines, timedPieces } from '../../vtt-words';
import SkinSubtitleBox from './SkinSubtitleBox.vue';

const { visible: visibleProp = true } = defineProps<{
    /** False while the controls are auto-hidden. */
    visible?: boolean;
}>();

const rootRef = ref<HTMLDivElement | null>(null);
// The primary track's lines and the second track's lines (drawn above the primary box).
const lines = ref<KaraokeWord[][]>([]);
const secondLines = ref<KaraokeWord[][]>([]);
let lastKey = '';
let media: HTMLMediaElement | null = null;
let boundTracks: TextTrack[] = [];
let observer: MutationObserver | null = null;
// The text track list events that change which tracks the element carries: 'change' for mode
// flips, addtrack/removetrack for tracks added or dropped (see attachMediaListeners).
const TRACK_LIST_EVENTS = ['change', 'addtrack', 'removetrack'] as const;
// The second track: a WebVTT track kept 'hidden', so the browser draws nothing for it and its
// cues are read here. Null when none is picked or the item has no such track.
let secondaryTrack: TextTrack | null = null;

const overlayStyle = computed(() => subtitleOverlayStyle(subtitleStyle.value));

// A second track set to Top sits at the top of the player's viewport; Bottom stacks it below
// the primary box in the bottom layer.
const topSecond = computed(
    () => subtitleStyle.value.secondaryPosition === 'top' && secondLines.value.length > 0,
);
const bottomStacks = computed(() =>
    topSecond.value ? [lines.value] : [lines.value, secondLines.value],
);

// Plain text of a cue without its raw payload (no WebVTT text): the DOM's cue HTML.
function cueFallback(cue: TextTrackCue): string {
    return guarded(
        '[skin-subtitles] reading cue HTML failed; cue shows empty',
        () => {
            if (typeof (cue as VTTCue).getCueAsHTML === 'function') {
                const holder = document.createElement('div');
                holder.append((cue as VTTCue).getCueAsHTML());
                return holder.textContent ?? '';
            }
            return '';
        },
        '',
    );
}

// One cue as karaoke lines. The raw payload keeps its timing tags; words are greyed until
// their time is reached.
function cueLines(cue: TextTrackCue, now: number): KaraokeWord[][] {
    const payload = (cue as VTTCue).text;
    const source =
        typeof payload === 'string'
            ? timedPieces(payload, cue.startTime)
            : [{ start: cue.startTime, text: cueFallback(cue) }];
    return karaokeLines(source, now);
}
function isSubtitleTrack(track: TextTrack): boolean {
    return track.kind === 'captions' || track.kind === 'subtitles';
}

// Lines of the cues the tracks are showing right now.
function visibleCueLines(mediaEl: HTMLMediaElement, now: number): KaraokeWord[][] {
    const next: KaraokeWord[][] = [];
    for (const track of mediaEl.textTracks) {
        if (isSubtitleTrack(track) && track.mode === 'showing' && track.activeCues) {
            for (const cue of track.activeCues) {
                next.push(...cueLines(cue, now));
            }
        }
    }
    return next;
}

// Lines of the second track's active cues (none while it is not hidden-and-loaded).
function secondaryCueLines(now: number): KaraokeWord[][] {
    const track = secondaryTrack;
    if (captionsHidden.value || track === null || track.mode !== 'hidden' || !track.activeCues) {
        return [];
    }
    const next: KaraokeWord[][] = [];
    for (const cue of track.activeCues) {
        next.push(...cueLines(cue, now));
    }
    return next;
}

function clearLines(): void {
    lines.value = [];
    secondLines.value = [];
    lastKey = '';
}

function refresh(): void {
    if (!media || typeof media.textTracks === 'undefined') {
        clearLines();
        return;
    }
    const primary = visibleCueLines(media, media.currentTime);
    const second = secondaryCueLines(media.currentTime);
    const key = JSON.stringify([primary, second]);
    if (key !== lastKey) {
        lastKey = key;
        lines.value = primary;
        secondLines.value = second;
    }
}

function findTrackByLabel(tracks: TextTrackList, label: string): TextTrack | null {
    for (const track of tracks) {
        if (isSubtitleTrack(track) && track.label === label) {
            return track;
        }
    }
    return null;
}

// Brings the second track in line with the picked label. A track the primary choice shows
// stays 'showing' (its cues are already drawn by the primary box). The previous second track
// goes back to 'disabled' so it stops loading cues.
function applySecondary(): void {
    const label = secondaryCaptionLabel.value;
    const next =
        label === null || !media || typeof media.textTracks === 'undefined'
            ? null
            : findTrackByLabel(media.textTracks, label);
    if (secondaryTrack !== null && secondaryTrack !== next && secondaryTrack.mode === 'hidden') {
        secondaryTrack.mode = 'disabled';
    }
    secondaryTrack = next;
    if (next !== null && next.mode === 'disabled') {
        next.mode = 'hidden';
    }
    refresh();
}

function unbind(): void {
    for (const track of boundTracks) {
        guarded(
            '[skin-subtitles] removing a cue listener failed',
            () => track.removeEventListener('cuechange', refresh),
            undefined,
        );
    }
    boundTracks = [];
    guarded(
        '[skin-subtitles] removing media listeners failed',
        () => {
            media?.removeEventListener('timeupdate', refresh);
            media?.removeEventListener('loadedmetadata', rebind);
        },
        undefined,
    );
    guarded(
        '[skin-subtitles] removing text track listeners failed',
        () => {
            for (const type of TRACK_LIST_EVENTS) {
                media?.textTracks?.removeEventListener(type, rebind);
            }
        },
        undefined,
    );
}

function bindTrack(track: TextTrack): void {
    guarded(
        '[skin-subtitles] adding a cue listener failed',
        () => {
            track.addEventListener('cuechange', refresh);
            boundTracks.push(track);
        },
        undefined,
    );
}

function attachMediaListeners(mediaEl: HTMLMediaElement): void {
    guarded(
        '[skin-subtitles] adding media listeners failed',
        () => {
            mediaEl.addEventListener('timeupdate', refresh);
            // A new source on the same element brings its own tracks: the second track is
            // looked up again then (a <track> added to an element fires no 'change').
            mediaEl.addEventListener('loadedmetadata', rebind);
        },
        undefined,
    );
    guarded(
        '[skin-subtitles] adding text track listeners failed',
        () => {
            for (const type of TRACK_LIST_EVENTS) {
                mediaEl.textTracks.addEventListener(type, rebind);
            }
        },
        undefined,
    );
}

function rebind(): void {
    unbind();
    if (!media || typeof media.textTracks === 'undefined') {
        clearLines();
        return;
    }
    for (const track of media.textTracks) {
        if (isSubtitleTrack(track)) {
            bindTrack(track);
        }
    }
    attachMediaListeners(media);
    applySecondary();
}

// Document styles do not reach an open shadow root, and <hlsjs-video> draws its cues inside
// one. The same ::cue rule as style.css (which covers a plain <video>) is added there.
const CUE_RULE = `video::cue {
    visibility: hidden;
    opacity: 0;
    color: transparent;
    background: transparent;
    text-shadow: none;
    outline: none;
}`;

// One constructed sheet per document: a sheet cannot be adopted across documents, and the
// player can move into a document PiP window.
const cueSheets = new WeakMap<Document, CSSStyleSheet>();

function cueSheetFor(doc: Document): CSSStyleSheet {
    let sheet = cueSheets.get(doc);
    if (!sheet) {
        const Sheet = doc.defaultView?.CSSStyleSheet ?? CSSStyleSheet;
        sheet = new Sheet();
        sheet.replaceSync(CUE_RULE);
        cueSheets.set(doc, sheet);
    }
    return sheet;
}

function hideShadowCues(el: Element): void {
    const root = el.shadowRoot;
    if (!root) {
        return;
    }
    const cueSheet = cueSheetFor(root.ownerDocument);
    const adopted = root.adoptedStyleSheets;
    if (!adopted.includes(cueSheet)) {
        root.adoptedStyleSheets = [...adopted, cueSheet];
    }
}

function findMedia(): void {
    const next = mediaElementIn(rootRef.value);
    if (next !== null) {
        hideShadowCues(next);
    }
    const mediaEl = next as unknown as HTMLMediaElement | null;
    if (mediaEl !== media) {
        unbind();
        media = mediaEl;
        rebind();
    }
}

onMounted(() => {
    findMedia();
    // The engine swaps video/hlsjs-video on source changes; re-find then.
    const host = rootRef.value?.closest('video-player');
    if (host && typeof MutationObserver !== 'undefined') {
        const mutations = new MutationObserver(() => findMedia());
        observer = mutations;
        const observing = guarded(
            '[skin-subtitles] observing the player for a new media element failed',
            () => {
                mutations.observe(host, { childList: true, subtree: true });
                return true;
            },
            false,
        );
        if (!observing) {
            observer = null;
        }
    }
});

watch(secondaryCaptionLabel, applySecondary);
// The captions toggle hides or shows the second track at once; a paused video fires no cue.
watch(captionsHidden, refresh);

// Furifont loads when furigana is first turned on; the reader and the face are then reused.
watch(
    () => subtitleStyle.value.furigana,
    (mode) => void ensureFurigana(mode),
    { immediate: true },
);

onBeforeUnmount(() => {
    guarded(
        '[skin-subtitles] disconnecting the media observer failed',
        () => observer?.disconnect(),
        undefined,
    );
    observer = null;
    unbind();
    media = null;
});
</script>

<template>
    <!-- Top: the second track sits at the top of the player's viewport, apart from the bottom stack. -->
    <div v-if="topSecond" class="skin-subtitles-layer top-4" aria-hidden="true">
        <div class="flex w-full justify-center">
            <skin-subtitle-box :lines="secondLines" :style="overlayStyle" />
        </div>
    </div>
    <div
        ref="rootRef"
        class="skin-subtitles-layer"
        :class="visibleProp ? 'bottom-[4.75rem]' : 'bottom-4'"
        aria-hidden="true"
    >
        <div class="flex w-full flex-col items-center gap-1">
            <skin-subtitle-box
                v-for="(stack, at) in bottomStacks"
                :key="at"
                :lines="stack"
                :style="overlayStyle"
            />
        </div>
    </div>
</template>

<style scoped>
@reference "@bakawatch/ui/style.css";

.skin-subtitles-layer {
    @apply pointer-events-none absolute inset-x-0 flex justify-center px-6 transition-[bottom] duration-150 ease-out;
}
</style>

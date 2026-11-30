// Vue-rendered subtitle overlay: reads the active cues of the media element's showing //
caption/subtitle tracks and draws them centred above the control bar. Words whose WebVTT timing //
tag has not been reached yet are greyed out (karaoke reveal). The native drawing is hidden //
(video::cue in style.css and the shadow-root copy below); track selection still flows through // the
player store (usePlayerSkin.selectTextTrack), this component only mirrors.
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';

import { subtitleOverlayStyle, subtitleStyle } from '../../subtitle-style';
import { type KaraokeWord, karaokeLines, timedPieces } from '../../vtt-words';

const { visible: visibleProp = true } = defineProps<{
    /** False while the controls are auto-hidden. */
    visible?: boolean;
}>();

const rootRef = ref<HTMLDivElement | null>(null);
const lines = ref<KaraokeWord[][]>([]);
let lastKey = '';
let media: HTMLMediaElement | null = null;
let boundTracks: TextTrack[] = [];
let observer: MutationObserver | null = null;

const overlayStyle = computed(() => subtitleOverlayStyle(subtitleStyle.value));

// Plain text of a cue without its raw payload (no WebVTT text): the DOM's cue HTML.
function cueFallback(cue: TextTrackCue): string {
    try {
        if (typeof (cue as VTTCue).getCueAsHTML === 'function') {
            const holder = document.createElement('div');
            holder.append((cue as VTTCue).getCueAsHTML());
            return holder.textContent ?? '';
        }
    } catch {
        // No cue HTML; show nothing for this cue.
    }
    return '';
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

function refresh(): void {
    if (!media || typeof media.textTracks === 'undefined') {
        lines.value = [];
        lastKey = '';
        return;
    }
    const next = visibleCueLines(media, media.currentTime);
    const key = JSON.stringify(next);
    if (key !== lastKey) {
        lastKey = key;
        lines.value = next;
    }
}

function unbind(): void {
    for (const track of boundTracks) {
        try {
            track.removeEventListener('cuechange', refresh);
        } catch {
            // Already torn down.
        }
    }
    boundTracks = [];
    try {
        media?.removeEventListener('timeupdate', refresh);
    } catch {
        // Already torn down.
    }
    try {
        media?.textTracks?.removeEventListener('change', rebind);
    } catch {
        // Already torn down.
    }
}

function bindTrack(track: TextTrack): void {
    try {
        track.addEventListener('cuechange', refresh);
        boundTracks.push(track);
    } catch {
        // Track does not support events.
    }
}

function attachMediaListeners(mediaEl: HTMLMediaElement): void {
    try {
        mediaEl.addEventListener('timeupdate', refresh);
    } catch {
        // Element does not support events.
    }
    try {
        mediaEl.textTracks.addEventListener('change', rebind);
    } catch {
        // List does not support events.
    }
}

function rebind(): void {
    unbind();
    if (!media || typeof media.textTracks === 'undefined') {
        lines.value = [];
        lastKey = '';
        return;
    }
    for (const track of media.textTracks) {
        if (isSubtitleTrack(track)) {
            bindTrack(track);
        }
    }
    attachMediaListeners(media);
    refresh();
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
    const host = rootRef.value?.closest('video-player');
    const next = (host?.querySelector('video, hlsjs-video') as Element | null) ?? null;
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
        observer = new MutationObserver(() => findMedia());
        try {
            observer.observe(host, { childList: true, subtree: true });
        } catch {
            observer = null;
        }
    }
});

onBeforeUnmount(() => {
    try {
        observer?.disconnect();
    } catch {
        // Already torn down.
    }
    observer = null;
    unbind();
    media = null;
});
</script>

<template>
    <div
        ref="rootRef"
        class="skin-subtitles-layer"
        :class="visibleProp ? 'bottom-[4.75rem]' : 'bottom-4'"
        aria-hidden="true"
    >
        <div v-if="lines.length > 0" class="skin-subtitles-box" :style="overlayStyle">
            <p v-for="(line, at) in lines" :key="at" class="skin-subtitles-line">
                <span
                    v-for="(word, wordAt) in line"
                    :key="wordAt"
                    :class="word.future ? 'opacity-40' : ''"
                >
                    {{ word.text }}
                </span>
            </p>
        </div>
    </div>
</template>

<style scoped>
@reference "@bakawatch/ui/style.css";

.skin-subtitles-layer {
    @apply pointer-events-none absolute inset-x-0 flex justify-center px-6 transition-[bottom] duration-150 ease-out;
}
</style>

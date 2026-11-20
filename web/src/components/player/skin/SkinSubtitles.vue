// Vue-rendered subtitle overlay (SYNC-181): reads the active cues of the media element's showing //
caption/subtitle tracks and draws them centred above the control bar. Words whose WebVTT timing //
tag has not been reached yet are greyed out (karaoke reveal). The native drawing is hidden //
(video::cue in style.css and the shadow-root copy below); track selection still flows through // the
player store (usePlayerSkin.selectTextTrack), this component only mirrors.
<script setup lang="ts">
    import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
    import { subtitleOverlayStyle, subtitleStyle } from '../../../player/subtitle-style';

    const props = withDefaults(
        defineProps<{
            /** False while the controls are auto-hidden. */
            visible?: boolean;
        }>(),
        { visible: true },
    );

    interface Word {
        text: string;
        future: boolean;
    }

    interface Piece {
        text: string;
        start: number;
    }

    const rootRef = ref<HTMLDivElement | null>(null);
    const lines = ref<Word[][]>([]);
    let lastKey = '';
    let media: HTMLMediaElement | null = null;
    let boundTracks: TextTrack[] = [];
    let observer: MutationObserver | null = null;

    const overlayStyle = computed(() => subtitleOverlayStyle(subtitleStyle.value));

    // WebVTT timestamp tag (<hh:mm:ss.mmm> or <mm:ss.mmm>) or any other tag (<c.class>, </c>, <v>).
    const TAG = /<((?:\d{2}:)?\d{2}:\d{2}\.\d{3})>|<[^>]*>/g;

    function parseTime(stamp: string): number {
        const parts = stamp.split(':');
        const seconds = Number.parseFloat(parts.pop() ?? '0');
        const minutes = Number.parseInt(parts.pop() ?? '0', 10);
        const hours = Number.parseInt(parts.pop() ?? '0', 10);
        return hours * 3600 + minutes * 60 + seconds;
    }

    // Decodes entities only. An HTML document parse would drop leading spaces of each piece; a
    // textarea (RCDATA) keeps them.
    function decode(text: string): string {
        const holder = document.createElement('textarea');
        holder.innerHTML = text;
        return holder.value;
    }

    // Splits a cue payload into text pieces, each with the time it starts at. The text before
    // the first timestamp starts with the cue.
    function pieces(payload: string, cueStart: number): Piece[] {
        const out: Piece[] = [];
        let start = cueStart;
        let last = 0;
        const push = (raw: string): void => {
            if (raw !== '') {
                out.push({ text: decode(raw), start });
            }
        };
        for (const match of payload.matchAll(TAG)) {
            const at = match.index ?? 0;
            push(payload.slice(last, at));
            if (match[1] !== undefined) {
                start = parseTime(match[1]);
            }
            last = at + match[0].length;
        }
        push(payload.slice(last));
        return out;
    }

    // One cue as lines of words. A word is future when its start time is still ahead.
    function cueLines(cue: TextTrackCue, now: number): Word[][] {
        const vtt = cue as VTTCue;
        const source: Piece[] =
            typeof vtt.text === 'string'
                ? pieces(vtt.text, cue.startTime)
                : [{ text: cueFallback(cue), start: cue.startTime }];
        const out: Word[][] = [[]];
        for (const piece of source) {
            piece.text.split('\n').forEach((part, index) => {
                if (index > 0) {
                    out.push([]);
                }
                if (part !== '') {
                    out[out.length - 1]?.push({ text: part, future: piece.start > now });
                }
            });
        }
        return out.filter((words) => words.some((word) => word.text.trim() !== ''));
    }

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

    function refresh(): void {
        if (!media || typeof media.textTracks === 'undefined') {
            lines.value = [];
            lastKey = '';
            return;
        }
        const now = media.currentTime;
        const next: Word[][] = [];
        for (const track of Array.from(media.textTracks)) {
            if (track.kind !== 'captions' && track.kind !== 'subtitles') {
                continue;
            }
            if (track.mode !== 'showing') {
                continue;
            }
            const active = track.activeCues ? Array.from(track.activeCues) : [];
            for (const cue of active) {
                next.push(...cueLines(cue, now));
            }
        }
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

    function rebind(): void {
        unbind();
        if (!media || typeof media.textTracks === 'undefined') {
            lines.value = [];
            lastKey = '';
            return;
        }
        for (const track of Array.from(media.textTracks)) {
            if (track.kind !== 'captions' && track.kind !== 'subtitles') {
                continue;
            }
            try {
                track.addEventListener('cuechange', refresh);
                boundTracks.push(track);
            } catch {
                // Track does not support events.
            }
        }
        try {
            media.addEventListener('timeupdate', refresh);
        } catch {
            // Element does not support events.
        }
        try {
            media.textTracks.addEventListener('change', rebind);
        } catch {
            // List does not support events.
        }
        refresh();
    }

    // Document styles do not reach an open shadow root, and <hlsjs-video> draws its cues inside
    // one. The same ::cue rule as style.css (which covers a plain <video>) is added there.
    const CUE_STYLE_ID = 'skin-cue-hide';
    const CUE_RULE = `video::cue {
    visibility: hidden;
    opacity: 0;
    color: transparent;
    background: transparent;
    text-shadow: none;
    outline: none;
}`;

    function hideShadowCues(el: Element): void {
        const root = el.shadowRoot;
        if (!root || root.getElementById(CUE_STYLE_ID)) {
            return;
        }
        const style = document.createElement('style');
        style.id = CUE_STYLE_ID;
        style.textContent = CUE_RULE;
        root.append(style);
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
        :class="props.visible ? 'bottom-[4.75rem]' : 'bottom-4'"
        aria-hidden="true"
    >
        <div v-if="lines.length > 0" class="skin-subtitles-box" :style="overlayStyle">
            <p v-for="(line, at) in lines" :key="at" class="skin-subtitles-line">
                <span
                    v-for="(word, wordAt) in line"
                    :key="wordAt"
                    :class="word.future ? 'opacity-40' : ''"
                    >{{
                        word.text
                    }}</span
                >
            </p>
        </div>
    </div>
</template>

<style scoped>
    @reference "../../../style.css";

    .skin-subtitles-layer {
        @apply pointer-events-none absolute inset-x-0 z-20 flex justify-center px-6 transition-[bottom] duration-150 ease-out;
    }

    .skin-subtitles-box {
        @apply max-w-[80%] rounded px-3 py-1 leading-snug text-shadow-skin-bar;
    }

    .skin-subtitles-line {
        @apply m-0;
    }
</style>

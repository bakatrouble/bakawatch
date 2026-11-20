// Vue-rendered subtitle overlay (SYNC-181): reads the active cues of the // media element's showing
caption/subtitle tracks and draws them centred // above the control bar. The native drawing is
hidden globally // (video::cue in style.css); track selection still flows through the player //
store (usePlayerSkin.selectTextTrack), this component only mirrors.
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

    const rootRef = ref<HTMLDivElement | null>(null);
    const lines = ref<string[]>([]);
    let media: HTMLMediaElement | null = null;
    let boundTracks: TextTrack[] = [];
    let observer: MutationObserver | null = null;

    const overlayStyle = computed(() => subtitleOverlayStyle(subtitleStyle.value));

    function cueText(cue: TextTrackCue): string {
        try {
            if (typeof (cue as VTTCue).getCueAsHTML === 'function') {
                const holder = document.createElement('div');
                holder.append((cue as VTTCue).getCueAsHTML());
                return holder.textContent ?? '';
            }
        } catch {
            // Fall through to the raw payload.
        }
        return (cue as VTTCue).text ?? '';
    }

    function refresh(): void {
        if (!media || typeof media.textTracks === 'undefined') {
            lines.value = [];
            return;
        }
        const next: string[] = [];
        for (const track of Array.from(media.textTracks)) {
            if (track.kind !== 'captions' && track.kind !== 'subtitles') {
                continue;
            }
            if (track.mode !== 'showing') {
                continue;
            }
            const active = track.activeCues ? Array.from(track.activeCues) : [];
            for (const cue of active) {
                for (const line of cueText(cue).split('\n')) {
                    const trimmed = line.trim();
                    if (trimmed !== '') {
                        next.push(trimmed);
                    }
                }
            }
        }
        const same =
            next.length === lines.value.length &&
            next.every((line, at) => line === lines.value[at]);
        if (!same) {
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
            media?.textTracks?.removeEventListener('change', rebind);
        } catch {
            // Already torn down.
        }
    }

    function rebind(): void {
        unbind();
        if (!media || typeof media.textTracks === 'undefined') {
            lines.value = [];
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
                {{ line }}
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

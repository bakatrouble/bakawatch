<script setup lang="ts">
    import '@videojs/html/video/player';
    import '@videojs/html/video/skin';
    import VideoJsPlayer from '../src/components/player/video/VideoJsPlayer.vue';

    // Frame measured on the room page: a 1px #1a1a1a border around the player; the
    // 390 frame has a further 1px #262626 inner edge. Coordinates are page pixels.
    const params = new URLSearchParams(window.location.search);
    const narrow = params.get('vp') === '390';
    const outer = narrow ? { l: 12, t: 92, w: 351, h: 700 } : { l: 16, t: 68, w: 884, h: 608 };
    const inner = narrow ? { w: 349, h: 698 } : { w: 882, h: 606 };
    const src = params.get('src') ?? 'https://drop.bakatrouble.me/out.mp4';

    // Stock Video.js skin (packaged video-skin) for comparison, stacked below the rebuilt frame.
    const stockTop = outer.t + outer.h + 40;
    const stockHtml = `<video-player class="block h-full w-full"><video-skin class="block h-full w-full"><video src="${src}" playsinline preload="auto" class="block h-full w-full object-contain"></video></video-skin></video-player>`;
</script>

<template>
    <div class="app-shell absolute inset-0 -z-10" aria-hidden="true" />
    <div
        class="absolute overflow-hidden rounded-xl border border-[#1a1a1a]"
        :style="{
            left: `${outer.l}px`,
            top: `${outer.t}px`,
            width: `${outer.w}px`,
            height: `${outer.h}px`,
        }"
    >
        <div
            class="absolute left-0 top-0 overflow-hidden"
            :class="narrow ? 'shadow-[inset_0_0_0_1px_#262626]' : ''"
            :style="{ width: `${inner.w}px`, height: `${inner.h}px` }"
        >
            <video-js-player :src="src" :use-hls="false" :playback-rate="1" />
        </div>
    </div>
    <div
        class="absolute bg-black"
        :style="{
            left: `${outer.l}px`,
            top: `${stockTop}px`,
            width: `${outer.w}px`,
            height: `${outer.h}px`,
        }"
    >
        <div
            class="absolute left-0 top-0 overflow-hidden"
            :style="{
                width: inner.w + 'px',
                height: inner.h + 'px',
                left: (outer.w - inner.w) / 2 + 'px',
                top: (outer.h - inner.h) / 2 + 'px',
            }"
        >
            <div class="h-full w-full" v-html="stockHtml" />
        </div>
    </div>
    <div
        class="absolute left-4 font-sans text-sm text-white"
        :style="{ top: `${stockTop - 26}px` }"
    >
        stock video.js skin (for comparison)
    </div>
</template>

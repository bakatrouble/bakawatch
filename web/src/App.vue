<script setup lang="ts">
  import { HlsVideo } from 'videojs-vue/media/hls'
  import { VideoPlayer } from 'videojs-vue/video/default'

  const mp4 = '/media/sample.mp4'
  const hls = '/media/sample/master.m3u8'
</script>

<template>
  <main>
    <h1>videojs-vue spike</h1>
    <video-player :src="mp4" title="MP4 (native media)" />
    <video-player :media="HlsVideo" :src="hls" title="HLS (hls.js adapter)" />
  </main>
</template>

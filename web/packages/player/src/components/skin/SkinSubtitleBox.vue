<script setup lang="ts">
// One subtitle box: the lines of one track, words greyed while not yet reached (karaoke), with
// furigana where it is on. Drawn by SkinSubtitles for the primary and the second track.
import type { CSSProperties } from 'vue';

import { furiganaPieces, okuriganaReader } from '../../furigana';
import type { KaraokeWord } from '../../vtt-words';

const { lines, style } = defineProps<{
    lines: KaraokeWord[][];
    style: CSSProperties;
}>();
</script>

<template>
    <div v-if="lines.length > 0" class="skin-subtitles-box" :style="style">
        <p v-for="(line, at) in lines" :key="at" class="skin-subtitles-line">
            <span
                v-for="(word, wordAt) in line"
                :key="wordAt"
                :class="word.future ? 'opacity-40' : ''"
            >
                <span
                    v-for="(piece, pieceAt) in furiganaPieces(word.text, okuriganaReader)"
                    :key="pieceAt"
                    :style="
                        piece.salt > 0 ? { fontFeatureSettings: `'salt' ${piece.salt}` } : undefined
                    "
                    >{{ piece.text }}</span
                >
            </span>
        </p>
    </div>
</template>

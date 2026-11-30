<script setup lang="ts">
// Color picker with the Nuxt UI API (v-model hex, disabled, size): a saturation/brightness
// selector, a hue track, and an optional opacity track. With `opacity` the value is
// #rrggbbaa; without it, #rrggbb. The HSV and hex conversions are local, so no color library
// is needed.
import { computed, ref, watch } from 'vue';

const {
    disabled: disabledProp = false,
    modelValue: modelValueProp = '#ffffff',
    opacity: opacityProp = false,
    size: sizeProp = 'md',
} = defineProps<{
    modelValue?: string;
    disabled?: boolean;
    size?: 'xs' | 'sm' | 'md' | 'lg' | 'xl';
    opacity?: boolean;
}>();

const emit = defineEmits<{ 'update:modelValue': [value: string] }>();

interface Hsv {
    hue: number;
    saturation: number;
    value: number;
}

const HEX = /^#?(?<value>[0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i;

function hexToRgb(hex: string): [number, number, number] {
    const match = HEX.exec(hex.trim());
    if (!match) {
        return [255, 255, 255];
    }
    const { value: captured = '' } = match.groups ?? {};
    const digits =
        captured.length === 3 ? [...captured].map((char) => char + char).join('') : captured;
    const rgbValue = Number.parseInt(digits.slice(0, 6), 16);
    return [(rgbValue >> 16) & 255, (rgbValue >> 8) & 255, rgbValue & 255];
}

// Alpha from an #rrggbbaa value; 1 when the value has no alpha.
function hexToAlpha(hex: string): number {
    const match = HEX.exec(hex.trim());
    if (!match || match[1].length !== 8) {
        return 1;
    }
    return Number.parseInt(match[1].slice(6, 8), 16) / 255;
}

function toHex2(value: number): string {
    return Math.round(value).toString(16).padStart(2, '0');
}

function hueOf([red, green, blue]: [number, number, number], max: number, delta: number): number {
    if (delta === 0) {
        return 0;
    }
    let hue = 0;
    if (max === red) {
        hue = ((green - blue) / delta) % 6;
    } else if (max === green) {
        hue = (blue - red) / delta + 2;
    } else {
        hue = (red - green) / delta + 4;
    }
    hue *= 60;
    return hue < 0 ? hue + 360 : hue;
}

function rgbToHsv(hex: string): Hsv {
    const [red, green, blue] = hexToRgb(hex).map((channel) => channel / 255);
    const max = Math.max(red, green, blue);
    const min = Math.min(red, green, blue);
    const delta = max - min;
    const hue = hueOf([red, green, blue], max, delta);
    return { hue, saturation: max === 0 ? 0 : (delta / max) * 100, value: max * 100 };
}

function hsvToRgb({ hue, saturation, value }: Hsv): [number, number, number] {
    const sat = saturation / 100;
    const val = value / 100;
    const chroma = val * sat;
    const x = chroma * (1 - Math.abs(((hue / 60) % 2) - 1));
    const offset = val - chroma;
    const sector = Math.floor(hue / 60) % 6;
    const [red, green, blue] = [
        [chroma, x, 0],
        [x, chroma, 0],
        [0, chroma, x],
        [0, x, chroma],
        [x, 0, chroma],
        [chroma, 0, x],
    ][sector];
    return [(red + offset) * 255, (green + offset) * 255, (blue + offset) * 255];
}

function hsvToHex(hsv: Hsv): string {
    return `#${hsvToRgb(hsv).map(toHex2).join('')}`;
}

// The value the picker emits: #rrggbbaa with the opacity track, #rrggbb without it.
function formatValue(hsv: Hsv, alpha: number): string {
    const hex = hsvToHex(hsv);
    return opacityProp ? `${hex}${toHex2(alpha * 255)}` : hex;
}

// The picker keeps its own HSV and alpha so dragging to a black or white point keeps the hue.
const hsv = ref<Hsv>(rgbToHsv(modelValueProp));
const alpha = ref(hexToAlpha(modelValueProp));
watch(
    () => modelValueProp,
    (value) => {
        if (formatValue(hsv.value, alpha.value).toLowerCase() === value.toLowerCase()) {
            return;
        }
        hsv.value = rgbToHsv(value);
        alpha.value = hexToAlpha(value);
    },
);

const selectorEl = ref<HTMLElement | null>(null);
const trackEl = ref<HTMLElement | null>(null);
const alphaEl = ref<HTMLElement | null>(null);
let drag: 'selector' | 'track' | 'alpha' | null = null;

function commit(nextHsv: Hsv, nextAlpha: number): void {
    hsv.value = nextHsv;
    alpha.value = nextAlpha;
    emit('update:modelValue', formatValue(nextHsv, nextAlpha));
}

function fraction(el: HTMLElement, event: PointerEvent, axis: 'x' | 'y'): number {
    const rect = el.getBoundingClientRect();
    const frac =
        axis === 'x'
            ? (event.clientX - rect.left) / rect.width
            : (event.clientY - rect.top) / rect.height;
    return Math.min(Math.max(frac, 0), 1);
}

function onSelector(event: PointerEvent): void {
    const el = selectorEl.value;
    if (!el) {
        return;
    }
    commit(
        {
            ...hsv.value,
            saturation: fraction(el, event, 'x') * 100,
            value: (1 - fraction(el, event, 'y')) * 100,
        },
        alpha.value,
    );
}

function onTrack(event: PointerEvent): void {
    const el = trackEl.value;
    if (!el) {
        return;
    }
    commit({ ...hsv.value, hue: fraction(el, event, 'y') * 360 }, alpha.value);
}

function onAlpha(event: PointerEvent): void {
    const el = alphaEl.value;
    if (!el) {
        return;
    }
    commit(hsv.value, 1 - fraction(el, event, 'y'));
}

const handlers = { alpha: onAlpha, selector: onSelector, track: onTrack };

function press(kind: 'selector' | 'track' | 'alpha', event: PointerEvent): void {
    if (disabledProp) {
        return;
    }
    drag = kind;
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    handlers[kind](event);
}

function move(event: PointerEvent): void {
    if (drag !== null && !disabledProp) {
        handlers[drag](event);
    }
}

function release(event: PointerEvent): void {
    drag = null;
    (event.currentTarget as HTMLElement).releasePointerCapture(event.pointerId);
}

const SIZE = { lg: 176, md: 168, sm: 160, xl: 184, xs: 152 } as const;
const side = computed(() => `${SIZE[sizeProp]}px`);

const hueColor = computed(() => hsvToHex({ hue: hsv.value.hue, saturation: 100, value: 100 }));
const currentColor = computed(() => hsvToHex(hsv.value));
const selectorStyle = computed(() => ({ backgroundColor: hueColor.value }));
const selectorThumbStyle = computed(() => ({
    backgroundColor: currentColor.value,
    left: `${hsv.value.saturation}%`,
    top: `${100 - hsv.value.value}%`,
}));
const trackThumbStyle = computed(() => ({
    backgroundColor: hueColor.value,
    top: `${(hsv.value.hue / 360) * 100}%`,
}));
const alphaTrackStyle = computed(() => ({
    backgroundImage: `linear-gradient(to top, ${currentColor.value}00, ${currentColor.value})`,
}));
const alphaThumbStyle = computed(() => ({
    backgroundColor: currentColor.value,
    top: `${(1 - alpha.value) * 100}%`,
}));
</script>

<template>
    <div
        data-uipkge
        data-slot="color-picker"
        class="inline-flex gap-4"
        :data-disabled="disabledProp ? '' : undefined"
    >
        <div
            ref="selectorEl"
            class="relative cursor-crosshair touch-none rounded-md select-none data-disabled:cursor-not-allowed"
            :style="{ width: side, height: side }"
            :data-disabled="disabledProp ? '' : undefined"
            @pointerdown="press('selector', $event)"
            @pointermove="move"
            @pointerup="release"
            @pointercancel="release"
        >
            <div
                class="relative size-full rounded-md"
                :style="selectorStyle"
                data-color-picker-background
            >
                <div class="absolute inset-0 rounded-md bg-linear-to-r from-white to-transparent" />
                <div class="absolute inset-0 rounded-md bg-linear-to-t from-black to-transparent" />
            </div>
            <div
                class="pointer-events-none absolute size-4 -translate-1/2 rounded-full ring-2 ring-foreground ring-white"
                :style="selectorThumbStyle"
            />
        </div>

        <div
            ref="trackEl"
            class="relative w-3 cursor-pointer touch-none rounded-md select-none"
            :style="{ height: side }"
            data-color-picker-track
            @pointerdown="press('track', $event)"
            @pointermove="move"
            @pointerup="release"
            @pointercancel="release"
        >
            <div
                class="absolute inset-0 rounded-md bg-[linear-gradient(to_bottom,#ff0000,#ffff00,#00ff00,#00ffff,#0000ff,#ff00ff,#ff0000)]"
            />
            <div
                class="pointer-events-none absolute left-1/2 size-4 -translate-1/2 rounded-full ring-2 ring-white"
                :style="trackThumbStyle"
            />
        </div>

        <div
            v-if="opacityProp"
            ref="alphaEl"
            class="relative w-3 cursor-pointer touch-none rounded-md select-none"
            :style="{ height: side }"
            data-color-picker-alpha
            @pointerdown="press('alpha', $event)"
            @pointermove="move"
            @pointerup="release"
            @pointercancel="release"
        >
            <div
                class="absolute inset-0 rounded-md bg-[conic-gradient(#808080_25%,#ffffff_0_50%,#808080_0_75%,#ffffff_0)] bg-size-[8px_8px]"
            />
            <div class="absolute inset-0 rounded-md" :style="alphaTrackStyle" />
            <div
                class="pointer-events-none absolute left-1/2 size-4 -translate-1/2 rounded-full ring-2 ring-white"
                :style="alphaThumbStyle"
            />
        </div>
    </div>
</template>

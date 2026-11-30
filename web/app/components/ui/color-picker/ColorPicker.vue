<script setup lang="ts">
    // Color picker with the Nuxt UI API (v-model hex, disabled, size): a saturation/brightness
    // selector, a hue track, and an optional opacity track. With `opacity` the value is
    // #rrggbbaa; without it, #rrggbb. The HSV and hex conversions are local, so no color library
    // is needed.
    import { computed, ref, watch } from 'vue';

    const props = withDefaults(
        defineProps<{
            modelValue?: string;
            disabled?: boolean;
            size?: 'xs' | 'sm' | 'md' | 'lg' | 'xl';
            opacity?: boolean;
        }>(),
        { modelValue: '#ffffff', disabled: false, size: 'md', opacity: false },
    );

    const emit = defineEmits<{ 'update:modelValue': [value: string] }>();

    type Hsv = { h: number; s: number; v: number };

    const HEX = /^#?([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i;

    function hexToRgb(hex: string): [number, number, number] {
        const match = HEX.exec(hex.trim());
        if (!match) return [255, 255, 255];
        let digits = match[1];
        if (digits.length === 3) digits = [...digits].map((c) => c + c).join('');
        const n = Number.parseInt(digits.slice(0, 6), 16);
        return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
    }

    // Alpha from an #rrggbbaa value; 1 when the value has no alpha.
    function hexToAlpha(hex: string): number {
        const match = HEX.exec(hex.trim());
        if (!match || match[1].length !== 8) return 1;
        return Number.parseInt(match[1].slice(6, 8), 16) / 255;
    }

    function toHex2(value: number): string {
        return Math.round(value).toString(16).padStart(2, '0');
    }

    function rgbToHsv(hex: string): Hsv {
        const [r, g, b] = hexToRgb(hex).map((c) => c / 255);
        const max = Math.max(r, g, b);
        const min = Math.min(r, g, b);
        const d = max - min;
        let h = 0;
        if (d !== 0) {
            if (max === r) h = ((g - b) / d) % 6;
            else if (max === g) h = (b - r) / d + 2;
            else h = (r - g) / d + 4;
            h *= 60;
            if (h < 0) h += 360;
        }
        return { h, s: max === 0 ? 0 : (d / max) * 100, v: max * 100 };
    }

    function hsvToRgb({ h, s, v }: Hsv): [number, number, number] {
        const sat = s / 100;
        const val = v / 100;
        const c = val * sat;
        const x = c * (1 - Math.abs(((h / 60) % 2) - 1));
        const m = val - c;
        const sector = Math.floor(h / 60) % 6;
        const [r, g, b] = [
            [c, x, 0],
            [x, c, 0],
            [0, c, x],
            [0, x, c],
            [x, 0, c],
            [c, 0, x],
        ][sector];
        return [(r + m) * 255, (g + m) * 255, (b + m) * 255];
    }

    function hsvToHex(hsv: Hsv): string {
        return `#${hsvToRgb(hsv).map(toHex2).join('')}`;
    }

    // The value the picker emits: #rrggbbaa with the opacity track, #rrggbb without it.
    function formatValue(hsv: Hsv, alpha: number): string {
        const hex = hsvToHex(hsv);
        return props.opacity ? `${hex}${toHex2(alpha * 255)}` : hex;
    }

    // The picker keeps its own HSV and alpha so dragging to a black or white point keeps the hue.
    const hsv = ref<Hsv>(rgbToHsv(props.modelValue));
    const alpha = ref(hexToAlpha(props.modelValue));
    watch(
        () => props.modelValue,
        (value) => {
            if (formatValue(hsv.value, alpha.value).toLowerCase() === value.toLowerCase()) return;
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
        const f = axis === 'x' ? (event.clientX - rect.left) / rect.width : (event.clientY - rect.top) / rect.height;
        return Math.min(Math.max(f, 0), 1);
    }

    function onSelector(event: PointerEvent): void {
        const el = selectorEl.value;
        if (!el) return;
        commit(
            {
                ...hsv.value,
                s: fraction(el, event, 'x') * 100,
                v: (1 - fraction(el, event, 'y')) * 100,
            },
            alpha.value,
        );
    }

    function onTrack(event: PointerEvent): void {
        const el = trackEl.value;
        if (!el) return;
        commit({ ...hsv.value, h: fraction(el, event, 'y') * 360 }, alpha.value);
    }

    function onAlpha(event: PointerEvent): void {
        const el = alphaEl.value;
        if (!el) return;
        commit(hsv.value, 1 - fraction(el, event, 'y'));
    }

    const handlers = { selector: onSelector, track: onTrack, alpha: onAlpha };

    function press(kind: 'selector' | 'track' | 'alpha', event: PointerEvent): void {
        if (props.disabled) return;
        drag = kind;
        (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
        handlers[kind](event);
    }

    function move(event: PointerEvent): void {
        if (drag !== null && !props.disabled) handlers[drag](event);
    }

    function release(event: PointerEvent): void {
        drag = null;
        (event.currentTarget as HTMLElement).releasePointerCapture(event.pointerId);
    }

    const SIZE = { xs: 152, sm: 160, md: 168, lg: 176, xl: 184 } as const;
    const side = computed(() => `${SIZE[props.size]}px`);

    const hueColor = computed(() => hsvToHex({ h: hsv.value.h, s: 100, v: 100 }));
    const currentColor = computed(() => hsvToHex(hsv.value));
    const selectorStyle = computed(() => ({ backgroundColor: hueColor.value }));
    const selectorThumbStyle = computed(() => ({
        backgroundColor: currentColor.value,
        left: `${hsv.value.s}%`,
        top: `${100 - hsv.value.v}%`,
    }));
    const trackThumbStyle = computed(() => ({
        backgroundColor: hueColor.value,
        top: `${(hsv.value.h / 360) * 100}%`,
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
        :data-disabled="props.disabled ? '' : undefined"
    >
        <div
            ref="selectorEl"
            class="relative cursor-crosshair touch-none rounded-md select-none data-[disabled]:cursor-not-allowed"
            :style="{ width: side, height: side }"
            :data-disabled="props.disabled ? '' : undefined"
            @pointerdown="press('selector', $event)"
            @pointermove="move"
            @pointerup="release"
            @pointercancel="release"
        >
            <div
                class="relative h-full w-full rounded-md"
                :style="selectorStyle"
                data-color-picker-background
            >
                <div class="absolute inset-0 rounded-md bg-gradient-to-r from-white to-transparent" />
                <div class="absolute inset-0 rounded-md bg-gradient-to-t from-black to-transparent" />
            </div>
            <div
                class="ring-foreground pointer-events-none absolute size-4 -translate-x-1/2 -translate-y-1/2 rounded-full ring-2 ring-white"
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
                class="pointer-events-none absolute left-1/2 size-4 -translate-x-1/2 -translate-y-1/2 rounded-full ring-2 ring-white"
                :style="trackThumbStyle"
            />
        </div>

        <div
            v-if="props.opacity"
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
                class="absolute inset-0 rounded-md bg-[conic-gradient(#808080_25%,#ffffff_0_50%,#808080_0_75%,#ffffff_0)] bg-[length:8px_8px]"
            />
            <div class="absolute inset-0 rounded-md" :style="alphaTrackStyle" />
            <div
                class="pointer-events-none absolute left-1/2 size-4 -translate-x-1/2 -translate-y-1/2 rounded-full ring-2 ring-white"
                :style="alphaThumbStyle"
            />
        </div>
    </div>
</template>

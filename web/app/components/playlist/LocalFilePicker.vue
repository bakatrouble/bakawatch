<script setup lang="ts">
    // Hidden file input for the fallback picker (no File System Access API).
    // Mounted once on the room page; registers its open function with the
    // localMediaFiles module so the composables can open it.
    import { onBeforeUnmount, onMounted, ref } from 'vue';
    import { registerFileInput } from '../../composables/localMediaFiles';

    const input = ref<HTMLInputElement | null>(null);
    let settle: ((files: File[]) => void) | null = null;
    let unregister: (() => void) | null = null;

    function finish(files: File[]): void {
        const resolve = settle;
        settle = null;
        resolve?.(files);
    }

    function open(accept: string, multiple: boolean): Promise<File[]> {
        const el = input.value;
        if (el === null) {
            return Promise.resolve([]);
        }
        el.accept = accept;
        el.multiple = multiple;
        // Reset so picking the same file again still fires change.
        el.value = '';
        return new Promise((resolve) => {
            finish([]);
            settle = resolve;
            el.click();
        });
    }

    function onChange(): void {
        finish(Array.from(input.value?.files ?? []));
    }

    onMounted(() => {
        unregister = registerFileInput(open);
    });

    onBeforeUnmount(() => {
        unregister?.();
        finish([]);
    });
</script>

<template>
    <input ref="input" type="file" hidden @change="onChange" @cancel="finish([])">
</template>

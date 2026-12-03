// The styled subtitle engine (JASSUB, libass compiled to WebAssembly). Only the overlay
// imports this module, and only when a viewer picks an ASS/SSA track, so the WASM payload
// stays out of every other page load.
import JASSUB from 'jassub';
import modernWasmWorkerUrl from 'jassub/dist/wasm/jassub-worker-modern.js?url';
import modernWasmUrl from 'jassub/dist/wasm/jassub-worker-modern.wasm?url';
import wasmWorkerUrl from 'jassub/dist/wasm/jassub-worker.js?url';
import wasmUrl from 'jassub/dist/wasm/jassub-worker.wasm?url';
// The library's own files, bundled as URLs (its README's custom-bundler form).
import jassubWorkerUrl from 'jassub/dist/worker/worker.js?worker&url';

export interface AssRenderer {
    destroy: () => Promise<void>;
}

// Draws the subtitle file at `subUrl` over `video`, synced to its playback time, with the
// item's own `fonts` (proxied URLs; the default font serves the rest). JASSUB places and
// sizes its own canvas on the video's box.
export function createAssRenderer(
    video: HTMLVideoElement,
    subUrl: string,
    fonts: readonly string[],
): AssRenderer {
    const instance = new JASSUB({
        fonts: [...fonts],
        modernWasmUrl,
        modernWasmWorkerUrl,
        subUrl,
        video,
        wasmUrl,
        wasmWorkerUrl,
        workerUrl: jassubWorkerUrl,
    });
    return {
        destroy: () => instance.destroy(),
    };
}

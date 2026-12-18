// Document Picture-in-Picture: the whole player element moves into a separate
// window that the browser keeps on top. The custom elements upgrade in that
// window and keep their store, so the skin, controls and shortcuts work there.
// Without the API the callers fall back to the element's own picture-in-picture.
import { guardedAsync } from '@bakawatch/shared/utils/guard.ts';
import { ref } from 'vue';

interface DocumentPipApi {
    requestWindow: (options?: { width?: number; height?: number }) => Promise<Window>;
}

interface Session {
    win: Window;
    host: HTMLElement;
    /** Stands in for the host in the page while the host is in the PiP window. */
    marker: Comment;
}

const PIP_WIDTH = 640;
const DEFAULT_ASPECT = 9 / 16;

export const documentPipActive = ref(false);

let session: Session | null = null;
let pending = false;

export function documentPipApi(): DocumentPipApi | null {
    const api = (globalThis as { documentPictureInPicture?: DocumentPipApi })
        .documentPictureInPicture;
    return api && typeof api.requestWindow === 'function' ? api : null;
}

/** The native <video>, which the engine keeps inside the <hlsjs-video> shadow root. */
export function findVideoElement(host: Element): HTMLVideoElement | null {
    const direct = host.querySelector('video');
    if (direct) {
        return direct;
    }
    for (const el of host.querySelectorAll('*')) {
        const inner = el.shadowRoot?.querySelector('video');
        if (inner) {
            return inner;
        }
    }
    return null;
}

function pictureAspect(host: Element): number {
    const video = findVideoElement(host);
    if (!video || video.videoWidth <= 0 || video.videoHeight <= 0) {
        return DEFAULT_ASPECT;
    }
    return video.videoHeight / video.videoWidth;
}

function copyPageStyles(target: Document): void {
    target.documentElement.className = document.documentElement.className;
    target.documentElement.dataset.theme = document.documentElement.dataset.theme ?? '';
    for (const node of document.querySelectorAll('style, link[rel="stylesheet"]')) {
        target.head.append(node.cloneNode(true));
    }
    target.body.style.cssText = 'margin:0;height:100vh;overflow:hidden;background:#000';
}

function endSession(closeWindow: boolean): void {
    const current = session;
    if (!current) {
        return;
    }
    session = null;
    documentPipActive.value = false;
    if (current.marker.parentNode) {
        current.marker.parentNode.replaceChild(current.host, current.marker);
    }
    if (closeWindow && !current.win.closed) {
        current.win.close();
    }
}

async function enterDocumentPip(host: HTMLElement): Promise<void> {
    const api = documentPipApi();
    const parent = host.parentNode;
    if (!api || !parent || session || pending) {
        return;
    }
    pending = true;
    await guardedAsync(
        async () => {
            await moveHostIntoPipWindow(host, api);
        },
        (error) => {
            console.error('documentPip.enterDocumentPip:', error);
            // The browser refused the window (no user activation, or closed); the page keeps the player.
        },
    );
    pending = false;
}

function adoptHostIntoWindow(host: HTMLElement, win: Window): void {
    const marker = document.createComment('document-pip');
    host.replaceWith(marker);
    copyPageStyles(win.document);
    win.document.body.append(host);
    session = { host, marker, win };
    documentPipActive.value = true;
    win.addEventListener('pagehide', () => endSession(false));
}

async function moveHostIntoPipWindow(host: HTMLElement, api: DocumentPipApi): Promise<void> {
    const width = PIP_WIDTH;
    const height = Math.round(width * pictureAspect(host));
    const win = await api.requestWindow({ height, width });
    const parent = host.parentNode;
    if (session || !parent) {
        win.close();
        return;
    }
    adoptHostIntoWindow(host, win);
}

/** Moves the player back into the page and closes the PiP window. */
export function exitDocumentPip(): void {
    endSession(true);
}

/**
 * Toggles the whole player in a document PiP window. Returns false when the
 * API or a native video is missing, so the caller can use the element's own
 * picture-in-picture instead.
 */
export function toggleDocumentPip(host: HTMLElement | null): boolean {
    if (session) {
        exitDocumentPip();
        return true;
    }
    if (pending) {
        return true;
    }
    if (!host || !documentPipApi() || findVideoElement(host) === null) {
        return false;
    }
    void enterDocumentPip(host);
    return true;
}

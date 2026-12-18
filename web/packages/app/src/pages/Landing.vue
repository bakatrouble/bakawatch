<!-- Landing page: the app branding and the room form, built on the hero block
     (glow and card). Typing a room name or pasting a link opens or creates the
     room; the dice makes a random one. -->
<script setup lang="ts">
import type { AnonymousRoomPair } from '@bakawatch/api/http/rooms.ts';
import { ApiError, api } from '@bakawatch/api/index.ts';
import { ensureAnonymousIdentity } from '@bakawatch/api/realtime/ws.ts';
import { useSession } from '@bakawatch/core/composables/useSession.ts';
import { guardedAsync } from '@bakawatch/shared/utils/guard.ts';
import { UiButton } from '@bakawatch/ui/components/button/index.ts';
import { UiCard } from '@bakawatch/ui/components/card/index.ts';
import { UiInput } from '@bakawatch/ui/components/input/index.ts';
import {
    UiTooltip,
    TooltipContent,
    TooltipTrigger,
} from '@bakawatch/ui/components/tooltip/index.ts';
import { Dices, Play } from '@lucide/vue';
import * as valibot from 'valibot';
import { onMounted, ref } from 'vue';
import { useRouter } from 'vue-router';

import logoSvg from '../../../../assets/favicon.svg';

const router = useRouter();
const { session, fetchMe } = useSession();

const error = ref('');
const room = ref('');

const slugSchema = valibot.pipe(
    valibot.string(),
    valibot.minLength(1, 'Slug is required.'),
    valibot.maxLength(128, 'At most 128 characters.'),
    valibot.regex(/^[a-z0-9\-_]+$/, 'Only a–z, 0–9, - and _.'),
);

function extractRoomId(input: string): string {
    const trimmed = input.trim();
    const match = /room\/(?<id>[^/?#]+)/.exec(trimmed);
    return match?.groups?.id ?? trimmed;
}

// Logged-in callers send no pair; anonymous callers send the browser-kept
// pair the room socket joins with (the server ignores it under a session).
function anonymousPair(): AnonymousRoomPair | null {
    if (session.value.status === 'logged-in') {
        return null;
    }
    const identity = ensureAnonymousIdentity();
    return { userId: identity.uid, userSecret: identity.secret };
}

function messageOf(caught: unknown): string {
    return caught instanceof Error ? caught.message : 'Room creation failed.';
}

// Creates the room over REST, then opens it: the room page joins the id.
async function createAndOpen(roomId: string | null): Promise<void> {
    error.value = '';
    await guardedAsync(
        async () => {
            const id = await api.rooms.createRoom(roomId, anonymousPair());
            await router.push({ name: 'room', params: { id } });
        },
        (error_) => {
            error.value = messageOf(error_);
        },
    );
}

// A named room for a logged-in caller: claim the name, or open the room
// that already holds it (slug_taken), the way a typed name always opened.
async function claimOrOpen(name: string): Promise<void> {
    error.value = '';
    try {
        const id = await api.rooms.createRoom(name, null);
        await router.push({ name: 'room', params: { id } });
    } catch (error_) {
        if (error_ instanceof ApiError && error_.code === 'slug-taken') {
            await router.push({ name: 'room', params: { id: name } });
            return;
        }
        error.value = messageOf(error_);
    }
}

// Random room: the server picks the slug.
async function onRandomRoom(): Promise<void> {
    error.value = '';
    if (!session.value.canCreateRooms) {
        error.value = 'Room creation is disabled for guests right now. Log in first.';
        return;
    }
    await createAndOpen(null);
}

async function openTypedName(id: string, input: string): Promise<boolean> {
    if (!session.value.canChooseSlug || id !== input) {
        return false;
    }
    const parsed = valibot.safeParse(slugSchema, id.toLowerCase());
    if (!parsed.success) {
        error.value = parsed.issues.map((issue) => issue.message).join(' ');
        return true;
    }
    await claimOrOpen(parsed.output);
    return true;
}

// A pasted link opens its room. A typed name is a create-or-open for a
// logged-in caller: a new name is claimed, a taken one opens the room.
// Anonymous callers only open.
async function onSubmit(): Promise<void> {
    const input = room.value.trim();
    const id = extractRoomId(input);
    if (id === '') {
        error.value = 'Paste a room link or id first.';
        return;
    }
    if (await openTypedName(id, input)) {
        return;
    }
    error.value = '';
    await router.push({ name: 'room', params: { id } });
}

onMounted(() => {
    void fetchMe();
});
</script>

<template>
    <main class="landing-page">
        <section
            data-slot="hero-waitlist-glow"
            class="relative overflow-hidden px-4 py-16 text-center sm:px-6 sm:py-24 lg:px-8"
        >
            <div
                class="pointer-events-none absolute top-1/4 left-1/2 -z-10 h-96 w-full max-w-4xl -translate-1/2 rounded-full bg-primary/15 blur-xl"
            />
            <div class="mx-auto flex max-w-xl flex-col items-center gap-4">
                <img :src="logoSvg" alt="" width="96" height="96" class="size-24" />
                <h1 class="text-4xl font-bold tracking-tight sm:text-5xl">bakawatch</h1>
            </div>
            <ui-card
                class="mx-auto mt-8 max-w-xl rounded-2xl border-border bg-card/95 p-6 text-left shadow-sm backdrop-blur-md sm:p-8"
            >
                <form
                    class="flex flex-col items-center gap-2 sm:flex-row"
                    aria-label="join or create a room"
                    @submit.prevent="onSubmit"
                >
                    <ui-input
                        v-model="room"
                        type="text"
                        placeholder="room-name-here"
                        aria-label="room link"
                        data-testid="landing-room-input"
                        class="h-11 min-w-0 flex-1 bg-background font-mono text-sm"
                    />
                    <ui-tooltip>
                        <tooltip-trigger>
                            <ui-button
                                variant="ghost"
                                size="icon"
                                type="button"
                                aria-label="random room"
                                data-testid="landing-random-room"
                                class="size-11 shrink-0"
                                @click="onRandomRoom"
                            >
                                <dices class="size-6" />
                            </ui-button>
                        </tooltip-trigger>
                        <tooltip-content>Generate a random slug</tooltip-content>
                    </ui-tooltip>
                    <ui-button
                        type="submit"
                        size="lg"
                        data-testid="landing-go-button"
                        class="h-11 w-full shrink-0 gap-2 px-6 font-semibold sm:w-auto"
                    >
                        <play class="size-4" />
                        <span>Go</span>
                    </ui-button>
                </form>
                <p v-if="error" class="mt-3 text-sm text-destructive" role="alert">{{ error }}</p>
            </ui-card>
        </section>
    </main>
</template>

<style scoped>
@reference "@bakawatch/ui/style.css";

.landing-page {
    @apply mx-auto flex w-full max-w-3xl flex-col px-4 flex-1 justify-center;
}
</style>

<!-- Landing page: the app branding and the room form, built on the hero block
     (glow and card). Typing a room name or pasting a link opens or creates the
     room; the dice makes a random one. -->
<script setup lang="ts">
    import { Dices, Play } from '@lucide/vue';
    import * as v from 'valibot';
    import { onMounted, ref } from 'vue';
    import { useRouter } from 'vue-router';
    import { Button as UiButton } from '@/components/ui/button';
    import { Card } from '@/components/ui/card';
    import { Input as UiInput } from '@/components/ui/input';
    import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
    import logoSvg from '../../assets/favicon.svg';
    import { ApiError, api } from '../api';
    import type { AnonymousRoomPair } from '../api/http/rooms';
    import { useSession } from '../composables/useSession';
    import { ensureAnonymousIdentity } from '../realtime/ws';

    const router = useRouter();
    const { session, fetchMe } = useSession();

    const error = ref('');
    const room = ref('');

    const slugSchema = v.pipe(
        v.string(),
        v.minLength(1, 'Slug is required.'),
        v.maxLength(128, 'At most 128 characters.'),
        v.regex(/^[a-z0-9\-_]+$/, 'Only a–z, 0–9, - and _.'),
    );

    function extractRoomId(input: string): string {
        const trimmed = input.trim();
        const match = /room\/([^/?#]+)/.exec(trimmed);
        return match?.[1] ?? trimmed;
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
        try {
            const id = await api.rooms.createRoom(roomId, anonymousPair());
            await router.push({ name: 'room', params: { id } });
        } catch (caught) {
            error.value = messageOf(caught);
        }
    }

    // A named room for a logged-in caller: claim the name, or open the room
    // that already holds it (slug_taken), the way a typed name always opened.
    async function claimOrOpen(name: string): Promise<void> {
        error.value = '';
        try {
            const id = await api.rooms.createRoom(name, null);
            await router.push({ name: 'room', params: { id } });
        } catch (caught) {
            if (caught instanceof ApiError && caught.code === 'slug-taken') {
                await router.push({ name: 'room', params: { id: name } });
                return;
            }
            error.value = messageOf(caught);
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
        if (session.value.canChooseSlug && id === input) {
            const parsed = v.safeParse(slugSchema, id.toLowerCase());
            if (!parsed.success) {
                error.value = parsed.issues.map((i) => i.message).join(' ');
                return;
            }
            await claimOrOpen(parsed.output);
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
                <img :src="logoSvg" alt="" width="96" height="96" class="size-24">
                <h1 class="text-4xl font-bold tracking-tight sm:text-5xl">bakawatch</h1>
            </div>
            <card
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
                    <tooltip>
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
                    </tooltip>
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
            </card>
        </section>
    </main>
</template>

<style scoped>
    @reference "../style.css";

    .landing-page {
        @apply mx-auto flex w-full max-w-3xl flex-col px-4 flex-1 justify-center;
    }
</style>

<!-- Landing page: what bakawatch is, one clear way to start a room, how it
     works, what it does, and the media compatibility check. -->
<script setup lang="ts">
    import { Dices, Play } from '@lucide/vue';
    import UButton from '@nuxt/ui/components/Button.vue';
    import UInput from '@nuxt/ui/components/Input.vue';
    import * as v from 'valibot';
    import { onMounted, ref } from 'vue';
    import { useRouter } from 'vue-router';
    import { ApiError, api } from '../api';
    import type { AnonymousRoomPair } from '../api/http/rooms';
    import MediaTester from '../components/playlist/MediaTester.vue';
    import { useSession } from '../composables/useSession';
    import { ensureAnonymousIdentity } from '../realtime/ws';

    const router = useRouter();
    const { session, fetchMe } = useSession();

    const error = ref('');
    const pasteLink = ref('');
    const customSlug = ref('');
    const mediaTab = ref<'url' | 'file'>('url');

    const steps = [
        {
            title: 'Name the room',
            text: 'Type a room name, paste a link someone sent you, or roll a random one.',
        },
        {
            title: 'Drop in what to watch',
            text: 'Paste any link, import a Jellyfin season, or share a file straight from your disk.',
        },
        {
            title: 'Everyone stays together',
            text: 'The room owns the clock. Pauses, seeks and speed changes land on every screen.',
        },
    ];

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

    // Custom slug (logged-in only): claimed over REST, or the existing room.
    async function onCustomSlug(): Promise<void> {
        const parsed = v.safeParse(slugSchema, customSlug.value.trim().toLowerCase());
        if (!parsed.success) {
            error.value = parsed.issues.map((i) => i.message).join(' ');
            return;
        }
        await claimOrOpen(parsed.output);
    }

    // A pasted link opens its room. A typed name is a create-or-open for a
    // logged-in caller: a new name is claimed, a taken one opens the room.
    // Anonymous callers only open.
    async function onPasteLink(): Promise<void> {
        const input = pasteLink.value.trim();
        const id = extractRoomId(input);
        if (id === '') {
            error.value = 'Paste a room link or id first.';
            return;
        }
        if (session.value.canChooseSlug && id === input) {
            await claimOrOpen(id.toLowerCase());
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
        <section class="landing-hero">
            <p class="landing-kicker">Watch parties, in sync</p>
            <h1 class="landing-title">bakawatch</h1>
            <p class="landing-lede">
                One shared player for everyone in the room. Somebody pauses, everyone pauses;
                somebody seeks, everyone follows — down to the same second.
            </p>

            <form
                class="landing-start"
                aria-label="join or create a room"
                @submit.prevent="onPasteLink"
            >
                <u-input
                    v-model="pasteLink"
                    class="landing-start-input"
                    type="text"
                    placeholder="room-name-here or a room link"
                    aria-label="room link"
                />
                <u-button
                    color="neutral"
                    variant="ghost"
                    square
                    type="button"
                    aria-label="random room"
                    title="Random room"
                    @click="onRandomRoom"
                >
                    <dices class="size-4" />
                </u-button>
                <u-button type="submit">
                    <play class="size-4" />
                    Go
                </u-button>
            </form>
            <p class="landing-hint">Type a room name to create or join — or paste a room link.</p>
            <p v-if="error !== ''" class="landing-error" role="alert">{{ error }}</p>
            <form
                v-if="session.status === 'logged-in' && session.canChooseSlug"
                class="landing-slug"
                @submit.prevent="onCustomSlug"
            >
                <u-input
                    v-model="customSlug"
                    class="min-w-0 flex-1 input-tint px-3"
                    type="text"
                    placeholder="Custom slug (logged in)"
                    aria-label="custom slug"
                />
                <u-button color="neutral" variant="subtle" type="submit">Create</u-button>
            </form>

            <ul class="landing-points">
                <li>No account needed</li>
                <li>Share files from your disk</li>
                <li>Self-hosted</li>
            </ul>
        </section>

        <section class="landing-section" aria-label="how it works">
            <h2 class="landing-heading">How it works</h2>
            <ol class="landing-steps">
                <li v-for="(step, index) in steps" :key="step.title" class="landing-step">
                    <span class="landing-step-number" aria-hidden="true">{{ index + 1 }}</span>
                    <h3 class="landing-step-title">{{ step.title }}</h3>
                    <p class="landing-step-text">{{ step.text }}</p>
                </li>
            </ol>
        </section>

        <section class="landing-section" aria-label="media compatibility check">
            <div class="landing-tester-head">
                <div>
                    <h2 class="landing-heading">Will it play?</h2>
                    <p class="landing-subheading">
                        Paste a media URL to check that bakawatch can resolve it and keep it in
                        sync.
                    </p>
                </div>
                <div class="landing-media-tabs" role="tablist" aria-label="media source">
                    <button
                        type="button"
                        role="tab"
                        :aria-selected="mediaTab === 'url'"
                        :class="
                            mediaTab === 'url' ? 'landing-tab landing-tab-active' : 'landing-tab'
                        "
                        @click="mediaTab = 'url'"
                    >
                        URL
                    </button>
                    <button
                        type="button"
                        role="tab"
                        :aria-selected="mediaTab === 'file'"
                        :class="
                            mediaTab === 'file' ? 'landing-tab landing-tab-active' : 'landing-tab'
                        "
                        @click="mediaTab = 'file'"
                    >
                        Local file
                    </button>
                </div>
            </div>
            <div v-if="mediaTab === 'url'" class="mt-4">
                <media-tester />
            </div>
            <p v-else class="landing-hint">
                Local files are shared from inside a room after you join.
            </p>
        </section>
    </main>
</template>

<style scoped>
    @reference "../style.css";

    .landing-page {
        @apply mx-auto flex w-full max-w-3xl flex-col px-4 pb-20;
    }

    /* Hero: the app's amber accent as a soft glow behind the title. */
    .landing-hero {
        @apply relative flex flex-col items-center pt-14 text-center sm:pt-20;
    }
    .landing-hero::before {
        content: "";
        position: absolute;
        inset: -3rem -10% auto;
        height: 22rem;
        z-index: -1;
        background: radial-gradient(
            ellipse 55% 60% at 50% 0%,
            color-mix(in oklab, var(--primary) 16%, transparent),
            transparent 70%
        );
        pointer-events: none;
    }

    .landing-kicker {
        @apply rounded-full border border-border bg-card/60 px-3 py-1 text-xs font-medium tracking-wide text-muted-foreground uppercase;
    }

    .landing-title {
        @apply mt-5 text-5xl font-bold tracking-tight sm:text-6xl;
    }

    .landing-lede {
        @apply mt-4 max-w-xl text-base text-balance text-muted-foreground sm:text-lg;
    }

    .landing-start {
        @apply mt-8 flex w-full max-w-xl items-center gap-1 rounded-2xl border border-border bg-black/40 p-2 shadow-lg;
    }
    .landing-start-input {
        @apply min-w-0 flex-1 border-0 bg-transparent px-0 text-base shadow-none;
    }

    .landing-hint {
        @apply mt-3 text-sm text-muted-foreground;
    }

    .landing-error {
        @apply mt-3 text-sm text-destructive;
    }

    .landing-slug {
        @apply mt-3 flex w-full max-w-xl gap-2;
    }

    .landing-points {
        @apply mt-6 flex flex-wrap justify-center gap-x-5 gap-y-2 text-xs text-muted-foreground;
    }
    .landing-points li {
        @apply flex items-center gap-1.5;
    }
    .landing-points li::before {
        content: "";
        @apply size-1 rounded-full bg-primary;
    }

    .landing-section {
        @apply mt-16 flex flex-col sm:mt-20;
    }

    .landing-heading {
        @apply text-xl font-semibold tracking-tight;
    }

    .landing-subheading {
        @apply mt-1.5 text-sm text-muted-foreground;
    }

    .landing-steps {
        @apply mt-6 grid gap-3 sm:grid-cols-3;
    }
    .landing-step {
        @apply relative rounded-xl border border-border bg-card/50 p-4;
    }
    .landing-step-number {
        @apply inline-flex size-6 items-center justify-center rounded-full bg-primary/15 text-xs font-semibold text-primary;
    }
    .landing-step-title {
        @apply mt-3 text-sm font-semibold;
    }
    .landing-step-text {
        @apply mt-1 text-sm text-muted-foreground;
    }

    .landing-tester-head {
        @apply flex flex-wrap items-end justify-between gap-3;
    }

    .landing-media-tabs {
        @apply flex rounded-lg border border-border bg-black/40 p-0.5 text-sm;
    }
    .landing-tab {
        @apply rounded-md px-3 py-1 text-muted-foreground hover:text-foreground;
    }
    .landing-tab-active {
        @apply bg-primary text-primary-foreground hover:text-primary-foreground;
    }
</style>

<!--
  Registration form inside AuthModal: username and password, then the OIDC row.
  Adapted from the uipkge Vue auth-sign-up block. Dropped from the block: the
  card chrome (the modal is the card), full name, email, the confirm-password
  field, the terms gate, GitHub/Google and the sign-in footer. The app's
  registration takes a username and a password checked against the server's
  minimum length; AuthModal owns the switch back to log in.
  Success goes to the parent; the session refresh lives here.
-->
<script setup lang="ts">
    import * as v from 'valibot';
    import { computed, ref } from 'vue';
    import { Alert } from '@/components/ui/alert';
    import { Button as UiButton } from '@/components/ui/button';
    import { Input as UiInput } from '@/components/ui/input';
    import { Label as UiLabel } from '@/components/ui/label';
    import { Separator } from '@/components/ui/separator';
    import { api } from '../../api';
    import { useRegisterMutation } from '../../api/mutations';
    import { usePasswordMinLength } from '../../composables/usePasswordMinLength';
    import { useSession } from '../../composables/useSession';

    const props = defineProps<{ idPrefix?: string }>();

    const emit = defineEmits<(e: 'success') => void>();

    const { fetchMe } = useSession();
    const registerMutation = useRegisterMutation();

    const username = ref('');
    const password = ref('');
    const busy = ref(false);
    const error = ref('');

    const usernameId = computed(() => `${props.idPrefix ?? 'register'}-username`);
    const passwordId = computed(() => `${props.idPrefix ?? 'register'}-password`);

    const minPassword = usePasswordMinLength();

    const schema = computed(() =>
        v.object({
            username: v.pipe(
                v.string(),
                v.minLength(3, 'Username needs 3–32 characters.'),
                v.maxLength(32, 'Username needs 3–32 characters.'),
                v.regex(/^[a-zA-Z0-9_.-]+$/, 'Username may use letters, digits, _ . -.'),
            ),
            password: v.pipe(
                v.string(),
                v.minLength(minPassword.value, `Password needs ${minPassword.value}+ characters.`),
            ),
        }),
    );

    function onOidc(): void {
        api.auth.startOidcLogin();
    }

    async function onSubmit(): Promise<void> {
        const parsed = v.safeParse(schema.value, {
            username: username.value,
            password: password.value,
        });
        if (!parsed.success) {
            error.value = parsed.issues.map((i) => i.message).join(' ');
            return;
        }
        busy.value = true;
        error.value = '';
        try {
            await registerMutation.mutateAsync(parsed.output);
            await fetchMe();
            emit('success');
        } catch (err) {
            error.value = err instanceof Error ? err.message : 'Registration failed.';
        } finally {
            busy.value = false;
        }
    }
</script>

<template>
    <div class="flex flex-col gap-4">
        <form class="flex flex-col gap-4" @submit.prevent="onSubmit">
            <div class="grid gap-2">
                <ui-label :for="usernameId">Username (3–32 chars, letters/digits/_ . -)</ui-label>
                <ui-input
                    :id="usernameId"
                    v-model="username"
                    class="input-tint"
                    name="username"
                    type="text"
                    autocomplete="username"
                />
            </div>
            <div class="grid gap-2">
                <ui-label :for="passwordId">Password (min {{ minPassword }} chars)</ui-label>
                <ui-input
                    :id="passwordId"
                    v-model="password"
                    class="input-tint"
                    name="password"
                    type="password"
                    autocomplete="new-password"
                />
            </div>
            <ui-button type="submit" class="w-full" :disabled="busy">
                {{ busy ? 'Registering…' : 'Register' }}
            </ui-button>
        </form>
        <alert v-if="error !== ''" variant="destructive" :title="error" />
        <div class="flex items-center gap-3">
            <separator class="flex-1" />
            <span class="text-muted-foreground text-xs uppercase">or continue with</span>
            <separator class="flex-1" />
        </div>
        <ui-button variant="outline" type="button" class="w-full" :disabled="busy" @click="onOidc">
            Continue with OIDC
        </ui-button>
    </div>
</template>

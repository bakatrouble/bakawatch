<!--
  Sign-in form inside AuthModal: username and password, then the OIDC row.
  Adapted from the uipkge Vue auth-sign-in block. Dropped from the block: the
  card chrome (the modal is the card), email, remember-me, forgot-password,
  GitHub/Google and the sign-up footer, because accounts are usernames, the
  only external provider is OIDC, and AuthModal owns the switch to register.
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
    import { useLoginMutation } from '../../api/mutations';
    import { useSession } from '../../composables/useSession';

    const props = defineProps<{ idPrefix?: string }>();

    const emit = defineEmits<(e: 'success') => void>();

    const { fetchMe } = useSession();
    const loginMutation = useLoginMutation();

    const username = ref('');
    const password = ref('');
    const busy = ref(false);
    const error = ref('');

    const usernameId = computed(() => `${props.idPrefix ?? 'login'}-username`);
    const passwordId = computed(() => `${props.idPrefix ?? 'login'}-password`);

    const schema = v.object({
        username: v.pipe(v.string(), v.minLength(3, 'Username needs 3+ characters.')),
        password: v.pipe(v.string(), v.minLength(1, 'Password is required.')),
    });

    function onOidc(): void {
        api.auth.startOidcLogin();
    }

    async function onSubmit(): Promise<void> {
        const parsed = v.safeParse(schema, { username: username.value, password: password.value });
        if (!parsed.success) {
            error.value = parsed.issues.map((i) => i.message).join(' ');
            return;
        }
        busy.value = true;
        error.value = '';
        try {
            await loginMutation.mutateAsync(parsed.output);
            await fetchMe();
            emit('success');
        } catch (err) {
            error.value = err instanceof Error ? err.message : 'Login failed.';
        } finally {
            busy.value = false;
        }
    }
</script>

<template>
    <div class="flex flex-col gap-4">
        <form class="flex flex-col gap-4" @submit.prevent="onSubmit">
            <div class="grid gap-2">
                <ui-label :for="usernameId">Username</ui-label>
                <ui-input
                    :id="usernameId"
                    v-model="username"
                    name="username"
                    type="text"
                    autocomplete="username"
                />
            </div>
            <div class="grid gap-2">
                <ui-label :for="passwordId">Password</ui-label>
                <ui-input
                    :id="passwordId"
                    v-model="password"
                    name="password"
                    type="password"
                    autocomplete="current-password"
                />
            </div>
            <ui-button type="submit" class="w-full" :disabled="busy">
                {{ busy ? 'Logging in…' : 'Log in' }}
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

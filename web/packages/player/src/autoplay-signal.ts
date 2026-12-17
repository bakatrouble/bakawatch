import { guarded } from '@bakawatch/shared/utils/guard.ts';
// Reads the browser's own autoplay signal before the room shows its click-to-play
// prompt. Only two sources exist and both are partial:
// - Permissions API `autoplay` (non-standard; Chromium rejects the name, so it is
//   unknown there): `granted` means allowed, `denied` means blocked.
// - Permissions Policy `autoplay` (`document.featurePolicy.allowsFeature`): `false`
//   means blocked; `true` says nothing about the user's own autoplay setting.
// Anything else is `unknown`, and the caller keeps the play-then-muted-retry path.

type AutoplaySignal = 'allowed' | 'blocked' | 'unknown';

interface AutoplayEnv {
    // Method form: the property form is not assignable to the DOM Permissions type.
    // oxlint-disable-next-line typescript/method-signature-style
    permissions?: { query(descriptor: { name: string }): Promise<{ state: string }> };
    featurePolicy?: { allowsFeature: (feature: string) => boolean };
}

// `featurePolicy` is missing from the DOM typings in some TypeScript lib sets.
function browserEnv(): AutoplayEnv {
    return {
        featurePolicy:
            typeof document === 'undefined'
                ? undefined
                : (document as { featurePolicy?: AutoplayEnv['featurePolicy'] }).featurePolicy,
        permissions: typeof navigator === 'undefined' ? undefined : navigator.permissions,
    };
}

function policyAllows(env: AutoplayEnv): boolean | undefined {
    return guarded(
        'autoplay-signal.policyAllows:',
        () => {
            return env.featurePolicy?.allowsFeature('autoplay');
        },
        undefined,
    );
}

export async function readAutoplaySignal(env: AutoplayEnv = browserEnv()): Promise<AutoplaySignal> {
    if (policyAllows(env) === false) {
        return 'blocked';
    }
    if (typeof env.permissions?.query !== 'function') {
        return 'unknown';
    }
    return permissionSignal(env);
}

async function permissionSignal(env: AutoplayEnv): Promise<AutoplaySignal> {
    try {
        const status = await env.permissions?.query({ name: 'autoplay' });
        if (status?.state === 'granted') {
            return 'allowed';
        }
        if (status?.state === 'denied') {
            return 'blocked';
        }
    } catch (error) {
        console.error('autoplay-signal.permissionSignal:', error);
        // Not a permission name this browser knows: no signal.
    }
    return 'unknown';
}

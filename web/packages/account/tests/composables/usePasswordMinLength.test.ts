import { describe, expect, it, vi } from 'vitest';

const policy = vi.hoisted(() => ({ value: undefined as number | undefined }));

vi.mock('@bakawatch/api/queries.ts', () => ({
    useAuthPolicyQuery: () => ({ data: policy }),
}));

import { PASSWORD_MIN_LENGTH_FLOOR } from '@bakawatch/shared/constants.ts';

import { usePasswordMinLength } from '../../src/composables/usePasswordMinLength';

describe('usePasswordMinLength', () => {
    it('uses the server floor until the policy has loaded', () => {
        policy.value = undefined;
        expect(usePasswordMinLength().value).toBe(PASSWORD_MIN_LENGTH_FLOOR);
    });

    it('follows the server minimum once loaded', () => {
        policy.value = 16;
        expect(usePasswordMinLength().value).toBe(16);
    });
});

import { describe, expect, it, vi } from 'vitest';

import { readAutoplaySignal } from '../src/autoplay-signal';

function permissionsReporting(state: string) {
    return { query: vi.fn(() => Promise.resolve({ state })) };
}

describe('readAutoplaySignal', () => {
    it('reports allowed when the Permissions API grants autoplay', async () => {
        expect(await readAutoplaySignal({ permissions: permissionsReporting('granted') })).toBe(
            'allowed',
        );
    });

    it('reports blocked when the Permissions API denies autoplay', async () => {
        expect(await readAutoplaySignal({ permissions: permissionsReporting('denied') })).toBe(
            'blocked',
        );
    });

    it('reports unknown when the Permissions API asks the user', async () => {
        expect(await readAutoplaySignal({ permissions: permissionsReporting('prompt') })).toBe(
            'unknown',
        );
    });

    it('reports unknown when the browser rejects the autoplay permission name', async () => {
        const permissions = {
            query: vi.fn(() => Promise.reject(new TypeError('not a valid PermissionName'))),
        };
        expect(await readAutoplaySignal({ permissions })).toBe('unknown');
    });

    it('reports unknown when there is no Permissions API at all', async () => {
        expect(await readAutoplaySignal({})).toBe('unknown');
    });

    it('reports blocked when the permissions policy disallows autoplay', async () => {
        const featurePolicy = { allowsFeature: vi.fn(() => false) };
        const permissions = permissionsReporting('granted');
        expect(await readAutoplaySignal({ featurePolicy, permissions })).toBe('blocked');
        expect(permissions.query).not.toHaveBeenCalled();
    });

    it('leaves the answer to the Permissions API when the policy allows autoplay', async () => {
        const featurePolicy = { allowsFeature: vi.fn(() => true) };
        expect(
            await readAutoplaySignal({
                featurePolicy,
                permissions: permissionsReporting('denied'),
            }),
        ).toBe('blocked');
        expect(
            await readAutoplaySignal({
                featurePolicy,
                permissions: permissionsReporting('granted'),
            }),
        ).toBe('allowed');
    });

    it('treats a throwing permissions policy check as no signal', async () => {
        const featurePolicy = {
            allowsFeature: () => {
                throw new Error('unsupported');
            },
        };
        expect(await readAutoplaySignal({ featurePolicy })).toBe('unknown');
    });
});

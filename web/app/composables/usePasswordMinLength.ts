// The server's password minimum for local accounts, from GET /api/auth/policy.
// Until the policy loads, the server floor is used: it never rejects a password
// the server accepts, and the server stays the authority on submit.
import { computed } from 'vue';
import { useAuthPolicyQuery } from '../api/queries';
import { PASSWORD_MIN_LENGTH_FLOOR } from '../constants';

export function usePasswordMinLength() {
    const { data } = useAuthPolicyQuery();
    return computed<number>(() => data.value ?? PASSWORD_MIN_LENGTH_FLOOR);
}

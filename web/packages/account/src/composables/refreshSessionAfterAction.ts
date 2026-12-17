import { guardedAsync } from '@bakawatch/shared/utils/guard.ts';
// Refresh the session once an account action has already succeeded (log in,
// log out, save, unlink, delete). The action stands even when the refresh
// fails, so the refresh error never reaches the caller: it is logged, and the
// action's own success side effects (close, emit, navigate) still run.

export async function refreshSessionAfterAction(fetchMe: () => Promise<unknown>): Promise<void> {
    await guardedAsync(
        () => fetchMe(),
        (error) => {
            console.error('session refresh after account action failed', error);
        },
    );
}

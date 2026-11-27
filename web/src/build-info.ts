/** Full git revision of this build (`unknown` when none was available). */
export const APP_REVISION: string = __APP_GIT_SHA__;

/** The short revision shown in the footer: seven characters, git's default. */
export const APP_REVISION_SHORT: string = APP_REVISION.slice(0, 7);

// Shared frontend constants.

// The lowest password length the server ever enforces (its floor for
// AUTH__PASSWORD_MIN_LENGTH). The live minimum comes from GET /api/auth/policy
// (usePasswordMinLength); this is only the value used before it loads.
export const PASSWORD_MIN_LENGTH_FLOOR = 8;

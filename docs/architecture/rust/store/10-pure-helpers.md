# Pure helpers: slugs, publish, CLI admin, throttle, tokens, leases

Files: `crates/store/src/slugs.rs`, `crates/store/src/publish.rs`,
`crates/store/src/cli_admin.rs` (constants and outcome; `set_site_role` is in
[07-sql-operations.md](07-sql-operations.md)), `crates/store/src/throttle.rs`,
`crates/store/src/tokens.rs`, `crates/store/src/leases.rs` (helpers; methods
in [09-repos-ephemeral.md](09-repos-ephemeral.md)).

These modules hold value types and pure functions. The I/O that serves them
lives in `sql/`, `valkey/`, `repos/` and `store/`.

## Slugs (`slugs.rs`)

| Item | Value / behaviour |
| --- | --- |
| `MAX_SLUG_LENGTH` | `128` |
| `RANDOM_SLUG_WORDS` | `3` (adverb–adjective–noun) |
| `RANDOM_SLUG_SEPARATOR` | `"-"` |
| `RESERVED_SLUGS` | `api`, `room`, `login`, `register`, `account`, `admin`, `privacy`, `terms`, `imprint`, `_next` |

`is_valid_slug(slug) -> bool`: non-empty, `len() <= 128` (bytes), and every
byte is ASCII lowercase, a digit, `-` or `_`.

`generate_random_slug() -> String`:
`petname::petname(3, "-").unwrap_or_default()`. The bundled word lists are
lowercase `[a-z]`, so output always satisfies `is_valid_slug`; callers still
check.

`looks_like_random_slug(slug) -> bool`: splits on `-`, requires exactly three
parts, and membership-tests adverb/adjective/noun against
`petname::Petnames::default()`. A custom slug with two dashes such as
`my-cool-room` counts as custom unless its words happen to be petname words in
order.

`SlugNormalizeError::Invalid`.

`normalize_custom_slug(raw) -> Result<String, SlugNormalizeError>`: trims,
lowercases, rejects when `!is_valid_slug` or the slug is reserved.
`bakawatch-ws` maps the failure to its store-flavoured `SlugError::Invalid`.

`is_permanent(state: &RoomState) -> bool`: `state.permanent ||
!looks_like_random_slug(&state.room_id)`. Custom-slug rooms are permanent
without a rewrite; only random-shaped slugs rely on the stored flag.

The doc comment notes that atomic claims (`claim_custom_slug`,
`claim_random_slug`, `release_slug`) and `SlugError` live in `bakawatch-ws`
(`realtime::room::lifecycle::slugs`), not here.

## Publish payload (`publish.rs`)

| Item | Value |
| --- | --- |
| `STATE_PUBLISH_MAX_BYTES` | `64 * 1024` |
| `state_publish_payload(state)` | `{"revision":N,"state":{...}}` when the JSON fits and is non-empty, else `{"revision":N,"state":null}` |

`serde_json::to_string(state).unwrap_or_default()` means a serialisation
failure (practically impossible for this type) yields an empty string and the
`state: null` branch. The function is pure so storage can publish without
depending on the realtime crate.

## CLI admin constants (`cli_admin.rs`)

| Item | Value / behaviour |
| --- | --- |
| `SITE_ROLE_ADMIN` | `"admin"` |
| `AUDIT_ADMIN_MAX_ENTRIES` | `10_000` |
| `now_secs()` | Unix seconds; `0` on a pre-epoch clock error |
| `CreateResult` | `Created { uid }`, `NameTaken` |

The `admin create` decision logic (`ensure_admin`) is documented as living in
the binary (`bakawatch_auth::admin::create`), which calls `AdminRepo`.

## Login-throttle types (`throttle.rs`)

| Item | Value |
| --- | --- |
| `LOGIN_FAIL_WINDOW_SECS` | `900` |
| `LOGIN_MAX_FAILS_PER_IP` | `10` |
| `LOGIN_MAX_FAILS_PER_USER` | `5` |
| `ThrottleSnapshot` | `{ ip_fails, user_fails, ip_ttl, user_ttl }` |
| `login_throttle_keys(client_ip, username)` | `(auth:fail:ip:{ip}, auth:fail:user:{username.to_lowercase()})` |

The snapshot is the one-shot read result; evaluation policy lives in
`bakawatch-api`.

## Token types and helpers (`tokens.rs`)

See [09-repos-ephemeral.md](09-repos-ephemeral.md#token-types-srctokensrs) for
the full field tables. Summary:

| Item | Behaviour |
| --- | --- |
| `MEDIA_PROXY_TTL_SECS` | 7 d; single definition, re-exported by `valkey` |
| `PROXY_TOKEN_BYTES` | 32 |
| `PROXY_PATH_PREFIX` | `"/api/media/proxy/"` |
| `proxy_url(token)` | Prefix + token |
| `ProxyPayload` | Stored JSON: `url`, `playlist_body?`, `referer?`, `user_agent?`, `room_id?`, `media_id?`, `created_at_ms` |
| `MintMeta` | Everything but `url`/`created_at_ms`, all optional |
| `TokenStoreError` | `Unavailable(String)` |
| `generate_token()` | 32 random bytes, base64url no pad |
| `url_sha256_hex(url)` | Lowercase hex SHA-256 |
| `synthetic_body_has_raw_uri(body)` | Fail-closed check for absolute `http(s)` URIs in a served synthetic playlist body |
| `StaleRefreshHook` | Trait fired on an upstream 401/403 for a payload with `room_id` and `media_id` |
| `NoopStaleRefresh` | Does nothing; the 409 stands |

`synthetic_body_has_raw_uri` looks for `uri="http://`, `uri="https://`,
`uri='http://`, `uri='https://` anywhere in the lowercased body, and for any
line whose trimmed start is `http://` or `https://`.

## Lease helpers (`leases.rs`)

Covered in [09-repos-ephemeral.md](09-repos-ephemeral.md#pure-helpers-leasesrs):
`LOCK_WAIT_POLL`, `lock_heartbeat_ttl_secs`, `extract_failover_wait_ms`,
`heartbeat_interval`, `fresh_lock_token`, `encode_pending_member`,
`parse_pending_member`, `RESOLVE_ABANDONED`, `reclaim_interval_ms`,
`LockError`, `ReclaimDecision`, `ReclaimOutcome`, and the four lock scripts.

## Where each helper is used

| Helper | Consumer |
| --- | --- |
| `normalize_custom_slug` | `sql/rooms.rs` (`register_room`, `find_room`, `rename_room`, `remove_room`), and `bakawatch-ws` for the wire error |
| `is_permanent` | `crates/realtime/src/room/lifecycle/sweep.rs` |
| `looks_like_random_slug` | `is_permanent`; room creation decides temporary vs permanent |
| `state_publish_payload` | `LiveRoomsRepo::publish` |
| `login_throttle_keys`, `ThrottleSnapshot` | `crates/auth/src/throttle.rs` |
| `generate_token`, `url_sha256_hex` | `bakawatch-media` mint, proxy handler, HLS cache, thumbnail keys |
| `proxy_url` | no caller in this workspace (callers build `/api/media/proxy/{token}` themselves) |
| `lock_heartbeat_ttl_secs`, `reclaim_interval_ms`, `encode_pending_member` | `bakawatch-media` yt-dlp lock and reclaim passes |

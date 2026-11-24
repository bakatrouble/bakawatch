# Configuration (SYNC-235)

The server builds its settings from ordered layers with `rune-config`.
Precedence, highest first:

1. **command-line flags** (`bakawatch [serve] --port 3000`),
2. **environment variables**,
3. **the `.env` file**, only when selected with `--env-file <path>` or
   `BAKAWATCH_ENV_FILE`,
4. **the TOML file**, only when selected with `--config <path>` or
   `BAKAWATCH_CONFIG`,
5. **built-in defaults**.

No file is searched by default: without `--config`/`--env-file` (or their
`BAKAWATCH_*` variables) nothing on disk is read, so production never picks up
a stray `./.env` or a per-user config. A file that *is* selected must exist and
parse; a bad value is reported with the layer it came from and the key, for
example `environment variable STORE__VALKEY_URL: ...` or
`project file /etc/bakawatch.toml: \`store.valkey_url\`: ...`.

## Names

Each setting belongs to the crate that owns it, in a section:

| Section | Owning crate | TOML | Environment | Flag |
| --- | --- | --- | --- | --- |
| (top level) | root | `port = 3000` | `PORT` | `--port` |
| `store` | `bakawatch-store` | `[store] valkey_url` | `STORE__VALKEY_URL` | `--valkey-url` |
| `media` | `bakawatch-media` | `[media] ytdlp_bin` | `MEDIA__YTDLP_BIN` | `--ytdlp-bin` |
| `realtime` | `bakawatch-realtime` | `[realtime] room_playlist_limit` | `REALTIME__ROOM_PLAYLIST_LIMIT` | `--room-playlist-limit` |
| `auth` | `bakawatch-auth` | `[auth] oidc_issuer` | `AUTH__OIDC_ISSUER` | `--oidc-issuer` |
| `telemetry` | `bakawatch-telemetry` | `[telemetry] log_filter` | `TELEMETRY__LOG_FILTER` | `--log-filter` |
| `api` | `bakawatch-api` | `[api] public_domain` | `API__PUBLIC_DOMAIN` | `--public-domain` |

Environment names are the TOML path in upper case, with `__` between the
section and the key. `PORT` is the only top-level setting. Flag names did not
change.

## Old-to-new environment names

Every environment variable was renamed by SYNC-235. Update deployment
manifests and `.env` files; the old names are ignored (they are not read and
not reported as an error).

| Before | After |
| --- | --- |
| `PORT` | `PORT` (unchanged) |
| `VALKEY_URL` | `STORE__VALKEY_URL` |
| `VALKEY_OP_TIMEOUT_MS` | `STORE__VALKEY_OP_TIMEOUT_MS` |
| `DATABASE_URL` | `STORE__DATABASE_URL` |
| `YTDLP_BIN` | `MEDIA__YTDLP_BIN` |
| `YTDLP_MAX_CONCURRENT` | `MEDIA__YTDLP_MAX_CONCURRENT` |
| `YTDLP_TIMEOUT_MS` | `MEDIA__YTDLP_TIMEOUT_MS` |
| `HTTP_PROXY` | `MEDIA__HTTP_PROXY` |
| `HTTPS_PROXY` | `MEDIA__HTTPS_PROXY` |
| `NO_PROXY` | `MEDIA__NO_PROXY` |
| `PROXY_ALLOW_PRIVATE_HOSTS` | `MEDIA__PROXY_ALLOW_PRIVATE_HOSTS` |
| `TEMP_ROOM_SWEEP_INTERVAL_SECS` | `REALTIME__TEMP_ROOM_SWEEP_INTERVAL_SECS` |
| `YOUTUBE_CAPTION_ENRICH` | `REALTIME__YOUTUBE_CAPTION_ENRICH` |
| `YOUTUBE_IFRAME_DEFAULT` | `REALTIME__YOUTUBE_IFRAME_DEFAULT` |
| `ROOM_PARTICIPANTS_LIMIT` | `REALTIME__ROOM_PARTICIPANTS_LIMIT` |
| `ROOM_PLAYLIST_LIMIT` | `REALTIME__ROOM_PLAYLIST_LIMIT` |
| `ROOM_ACTION_LOG_LIMIT` | `REALTIME__ROOM_ACTION_LOG_LIMIT` |
| `PLAYLIST_IMPORT_MAX_ITEMS` | `REALTIME__PLAYLIST_IMPORT_MAX_ITEMS` |
| `PASSWORD_MIN_LENGTH` | `AUTH__PASSWORD_MIN_LENGTH` |
| `LOCAL_AUTH_ENABLED` | `AUTH__LOCAL_AUTH_ENABLED` |
| `ALLOW_ANONYMOUS` | `AUTH__ALLOW_ANONYMOUS` |
| `OIDC_ISSUER` | `AUTH__OIDC_ISSUER` |
| `OIDC_CLIENT_ID` | `AUTH__OIDC_CLIENT_ID` |
| `OIDC_CLIENT_SECRET` | `AUTH__OIDC_CLIENT_SECRET` |
| `OIDC_REDIRECT_URL` | `AUTH__OIDC_REDIRECT_URL` |
| `OTEL_EXPORTER_OTLP_ENDPOINT` | `TELEMETRY__OTEL_EXPORTER_OTLP_ENDPOINT` |
| `OTEL_SERVICE_NAME` | `TELEMETRY__OTEL_SERVICE_NAME` |
| `BAKAWATCH_LOG` | `TELEMETRY__LOG_FILTER` |
| `PUBLIC_DOMAIN` | `API__PUBLIC_DOMAIN` |
| `EMBED_FRAME_ANCESTORS` | `API__EMBED_FRAME_ANCESTORS` |

New in SYNC-235: `BAKAWATCH_CONFIG` (same as `--config`) and
`BAKAWATCH_ENV_FILE` (same as `--env-file`).

Not part of the layered config, and therefore unchanged: `WEB_DEV_URL` (read
by the debug-build SPA bundle), `THUMBNAIL_CACHE_DIR` (thumbnail disk cache),
and the test-only `VALKEY_TEST_URL` / `BAKAWATCH_TEST_POSTGRES_URL`.

## TOML file

```toml
port = 3000

[store]
valkey_url = "redis://valkey:6379"
database_url = "postgres://bakawatch:secret@db:5432/bakawatch"
valkey_op_timeout_ms = 2000

[media]
ytdlp_bin = "/usr/local/bin/yt-dlp"
ytdlp_max_concurrent = 2
# A list is a TOML array; the environment form is comma-separated.
proxy_allow_private_hosts = ["jellyfin.lan", "192.168.1.20", "10.0.0.0/24"]

[auth]
allow_anonymous = true
oidc_issuer = "https://id.example/"

[telemetry]
log_filter = "info,bakawatch=debug"
```

Unknown keys are ignored (there is no `deny_unknown_fields`), so a file shared
with another tool does not break startup. Keys keep the flag names in
`snake_case`.

## Value rules

- **Booleans** accept `true`/`false`, `1`/`0`, `yes`/`no`, `on`/`off` (any
  case) from the environment and the `.env` file. That is a superset of the
  `true`/`false` clap's parser accepted before SYNC-235: `.env` files
  commonly carry `1`/`0`, and the wider spelling set cannot be mistaken for
  anything else. Flags stay strict (`--allow-anonymous`, or
  `--allow-anonymous=false`); a TOML file uses real TOML booleans. An empty
  value is an error.
- **Numbers** are integers; ranges are checked once, after merging, so a flag
  and an environment value get the same rule and the same message
  (`STORE__VALKEY_OP_TIMEOUT_MS` 1..=60000, `MEDIA__YTDLP_TIMEOUT_MS`
  1000..=120000, `REALTIME__TEMP_ROOM_SWEEP_INTERVAL_SECS` 60..=86400,
  `REALTIME__ROOM_PARTICIPANTS_LIMIT` 1..=100, `REALTIME__ROOM_PLAYLIST_LIMIT`
  1..=200, `REALTIME__ROOM_ACTION_LOG_LIMIT` 1..=1000,
  `AUTH__PASSWORD_MIN_LENGTH` at least 8, `MEDIA__YTDLP_MAX_CONCURRENT` at
  least 1).
- **Lists** are comma-separated in the environment and a TOML array in a file;
  entries are trimmed and empty entries dropped.
- **Empty values** pass through as-is: an empty number or boolean fails to
  load, an empty optional string becomes `""`, and an empty
  `STORE__VALKEY_URL` is reported as missing.

## `.env` files

`--env-file <path>` or `BAKAWATCH_ENV_FILE` reads one `.env` file, above the
TOML file and below the environment. It uses the same names as the
environment (`STORE__VALKEY_URL=...`). Values are taken literally: `${VAR}`
expansion and command substitution are not performed. The file is never read
without being named, and the loader never writes to the process environment.

## Secrets

`AUTH__OIDC_CLIENT_SECRET`, `STORE__DATABASE_URL`, `STORE__VALKEY_URL`, and the
three proxy URLs never appear in the startup summary or in the per-key source
report (logged at `debug`): the summary prints the Valkey URL with credentials
replaced by `***` and the proxies as set/unset, and the report hides
secret-looking keys plus the URL-valued ones.

# bakawatch

A room-based synchronized media watch server. Rooms share a playlist; the
server keeps every participant's playback in step. Media URLs are resolved
server-side (yt-dlp, direct streams), thumbnails and durations are probed with
ffmpeg, and all outbound media traffic goes through an in-process SSRF-guarded
egress proxy.

- Rust API and realtime engine (`crates/`), Vue web app (`web/`).
- State lives in Valkey (live room state) and SQL (accounts, room records).
- The binary embeds the built web app in release builds.

## Quick start (Docker Compose)

```sh
docker compose up --build
```

The app listens on `http://127.0.0.1:3000` (set `WEB_PORT` to change the host
port). Compose starts Valkey and passes `STORE__VALKEY_URL` to the app. Other
settings come from an optional `.env` file next to `docker-compose.yml`; start
from `.env.example`.

Create an account from inside the container:

```sh
docker compose exec web bakawatch admin create <username>
```

## Running from source

Requirements: Rust (stable, edition 2024), a Valkey server, `yt-dlp`, `ffmpeg`
and `ffprobe`, and pnpm 12.21.0 for the web app.

```sh
# Valkey on localhost:6379, then:
cargo run -- serve --valkey-url redis://127.0.0.1:6379

# Web app (dev server; debug builds of the binary reverse-proxy it):
cd web && pnpm install && pnpm run dev
```

Without `--config` or `--env-file`, no file is read. Settings come from flags
and environment variables only.

## Configuration reference

### How settings are loaded

Settings come from five layers, highest first:

1. **Command-line flags**: `bakawatch [serve] --port 3000`.
2. **Environment variables**.
3. **A `.env` file**, read only when named with `--env-file <path>` or
   `BAKAWATCH_ENV_FILE`. Values are literal; no `${VAR}` expansion.
4. **A TOML file**, read only when named with `--config <path>` or
   `BAKAWATCH_CONFIG`.
5. **Built-in defaults** (listed below).

A file that is named must exist and parse. Errors name the layer and the key,
for example `environment variable STORE__VALKEY_URL: ...`.

### Names

Each setting has a TOML key, an environment variable, and a flag:

- **TOML**: `section.key`, in `snake_case`. The top-level `port` is the only
  key outside a section.
- **Environment**: the TOML path in upper case with `__` between section and
  key, for example `MEDIA__YTDLP_BIN`. `PORT` is the only top-level variable.
- **Flag**: the key in `kebab-case`, for example `--ytdlp-bin`.

Unknown TOML keys are ignored, so a file shared with another tool does not
break startup.

### Value rules

- **Booleans** accept `true`/`false`, `1`/`0`, `yes`/`no`, `on`/`off` (any case)
  in environment and `.env` values. A flag takes `--name` for true, or
  `--name=false`. A TOML file uses real booleans.
- **Numbers** are integers. Ranges are checked after all layers merge, so a
  value is rejected with the same message from any layer.
- **Lists** are comma-separated in the environment and a TOML array in a file.
  Entries are trimmed and empty entries are dropped.
- **Empty values** from the environment or `.env` fail for numbers and
  booleans. An empty required URL is reported as missing.

### Settings

Defaults are shown as they apply when the key is absent from every layer.
"Required" means the server will not start without a value.

#### Top level

| TOML | Environment | Flag | Default | Notes |
| --- | --- | --- | --- | --- |
| `port` | `PORT` | `--port` | `3000` | HTTP listen port. |

#### `[store]`: Valkey and SQL

| TOML | Environment | Flag | Default | Notes |
| --- | --- | --- | --- | --- |
| `valkey_url` | `STORE__VALKEY_URL` | `--valkey-url` | required | Must start with `redis://` or `rediss://`. |
| `valkey_op_timeout_ms` | `STORE__VALKEY_OP_TIMEOUT_MS` | `--valkey-op-timeout-ms` | `2000` | Per-operation bound, 1..=60000 ms. |
| `database_url` | `STORE__DATABASE_URL` | `--database-url` | `sqlite://data/bakawatch.db` | `sqlite:` or `postgres://`. The SQLite file is created on first start. |

#### `[media]`: yt-dlp, ffmpeg, egress

| TOML | Environment | Flag | Default | Notes |
| --- | --- | --- | --- | --- |
| `ytdlp_bin` | `MEDIA__YTDLP_BIN` | `--ytdlp-bin` | `yt-dlp` | Path or name of the yt-dlp binary. |
| `ytdlp_max_concurrent` | `MEDIA__YTDLP_MAX_CONCURRENT` | `--ytdlp-max-concurrent` | `2` | At least 1. |
| `ytdlp_timeout_ms` | `MEDIA__YTDLP_TIMEOUT_MS` | `--ytdlp-timeout-ms` | `30000` | 1000..=120000 ms. |
| `egress_listen` | `MEDIA__EGRESS_LISTEN` | `--egress-listen` | `127.0.0.1:0` | Loopback address for the egress proxy. Non-loopback is refused at startup. Port `0` picks a free port. |
| `http_proxy` | `MEDIA__HTTP_PROXY` | `--http-proxy` | unset | Upstream proxy the egress forwards to, `http://[user:password@]host:port`. Not the proxy the app reads. |
| `https_proxy` | `MEDIA__HTTPS_PROXY` | `--https-proxy` | unset | Upstream for targets on port 443, same form. An `https://` value fails startup. |
| `no_proxy` | `MEDIA__NO_PROXY` | `--no-proxy` | unset | Hosts dialed directly, bypassing the upstream. `*` matches all; a bare name matches the host and its subdomains; `.name` matches subdomains only. |
| `proxy_allow_private_hosts` | `MEDIA__PROXY_ALLOW_PRIVATE_HOSTS` | `--proxy-allow-private-hosts` | empty | Hostnames, IPs, or CIDRs exempt from the private-address block. Cloud metadata addresses and hostnames can never be listed. |

#### `[realtime]`: rooms and imports

| TOML | Environment | Flag | Default | Notes |
| --- | --- | --- | --- | --- |
| `temp_room_sweep_interval_secs` | `REALTIME__TEMP_ROOM_SWEEP_INTERVAL_SECS` | `--temp-room-sweep-interval-secs` | `600` | 60..=86400 s. |
| `youtube_caption_enrich` | `REALTIME__YOUTUBE_CAPTION_ENRICH` | `--youtube-caption-enrich` | `false` | Fetch YouTube captions through yt-dlp. |
| `youtube_iframe_default` | `REALTIME__YOUTUBE_IFRAME_DEFAULT` | `--youtube-iframe-default` | `false` | Play YouTube items through the official IFrame Player API by default. |
| `room_participants_limit` | `REALTIME__ROOM_PARTICIPANTS_LIMIT` | `--room-participants-limit` | `100` | 1..=100. |
| `room_playlist_limit` | `REALTIME__ROOM_PLAYLIST_LIMIT` | `--room-playlist-limit` | `50` | 1..=200 items. |
| `room_action_log_limit` | `REALTIME__ROOM_ACTION_LOG_LIMIT` | `--room-action-log-limit` | `500` | 1..=1000 entries. |
| `playlist_import_max_items` | `REALTIME__PLAYLIST_IMPORT_MAX_ITEMS` | `--playlist-import-max-items` | `50` | Entries enumerated per import preview. |

#### `[auth]`: accounts and OIDC

| TOML | Environment | Flag | Default | Notes |
| --- | --- | --- | --- | --- |
| `password_min_length` | `AUTH__PASSWORD_MIN_LENGTH` | `--password-min-length` | `12` | At least 8. |
| `local_auth_enabled` | `AUTH__LOCAL_AUTH_ENABLED` | `--local-auth-enabled` | `true` | Username and password accounts. |
| `allow_anonymous` | `AUTH__ALLOW_ANONYMOUS` | `--allow-anonymous` | `true` | Anonymous users may create rooms. |
| `oidc_issuer` | `AUTH__OIDC_ISSUER` | `--oidc-issuer` | unset | OIDC issuer URL. OIDC sign-in is enabled only when all four `oidc_*` values are non-empty; a partial set leaves it off without an error. |
| `oidc_client_id` | `AUTH__OIDC_CLIENT_ID` | `--oidc-client-id` | unset | OIDC client id. |
| `oidc_client_secret` | `AUTH__OIDC_CLIENT_SECRET` | `--oidc-client-secret` | unset | Never printed in logs or the startup summary. |
| `oidc_redirect_url` | `AUTH__OIDC_REDIRECT_URL` | `--oidc-redirect-url` | unset | Must match the redirect registered with the provider. |

#### `[telemetry]`: logs and traces

| TOML | Environment | Flag | Default | Notes |
| --- | --- | --- | --- | --- |
| `log_filter` | `TELEMETRY__LOG_FILTER` | `--log-filter` | `info` | A `tracing` filter, for example `info,bakawatch=debug`. |
| `otel_exporter_otlp_endpoint` | `TELEMETRY__OTEL_EXPORTER_OTLP_ENDPOINT` | `--otel-exporter-otlp-endpoint` | unset | OTLP/HTTP collector base URL. Traces are off when unset. |
| `otel_service_name` | `TELEMETRY__OTEL_SERVICE_NAME` | `--otel-service-name` | `bakawatch` | The `service.name` resource attribute. |

#### `[api]`: public origin and embedding

| TOML | Environment | Flag | Default | Notes |
| --- | --- | --- | --- | --- |
| `public_domain` | `API__PUBLIC_DOMAIN` | `--public-domain` | unset | The public origin. Used for CORS, CSP `frame-ancestors`, and `Secure` cookies. Unset means local development. |
| `embed_frame_ancestors` | `API__EMBED_FRAME_ANCESTORS` | `--embed-frame-ancestors` | unset | Extra origins allowed to embed rooms, space-separated. |

### Environment-only settings

These are read directly from the environment, outside the layered config:

| Variable | Purpose |
| --- | --- |
| `BAKAWATCH_CONFIG` | Same as `--config`. |
| `BAKAWATCH_ENV_FILE` | Same as `--env-file`. |
| `WEB_DEV_URL` | Debug builds: the Vite dev server the binary reverse-proxies. |
| `THUMBNAIL_CACHE_DIR` | Directory for the thumbnail disk cache. |

### Example TOML

Every key above, with a sample value where the default is not what you want.
Save it as a file and pass it with `--config`. Environment variables and flags
still take precedence over it.

```toml
# bakawatch.toml
port = 3000

[store]
valkey_url = "redis://valkey:6379"        # required
valkey_op_timeout_ms = 2000
database_url = "postgres://bakawatch:change-me@db:5432/bakawatch"

[media]
ytdlp_bin = "/usr/local/bin/yt-dlp"
ytdlp_max_concurrent = 2
ytdlp_timeout_ms = 30000
egress_listen = "127.0.0.1:0"
# Upstream proxy the egress forwards to (http:// only; optional).
http_proxy = "http://proxy.lan:3128"
https_proxy = "http://proxy.lan:3128"
# Hosts dialed directly, bypassing the upstream.
no_proxy = ".internal.example,printer.lan"
# A list is a TOML array here; the environment form is comma-separated.
proxy_allow_private_hosts = ["jellyfin.lan", "192.168.1.20", "10.0.0.0/24"]

[realtime]
temp_room_sweep_interval_secs = 600
youtube_caption_enrich = false
youtube_iframe_default = false
room_participants_limit = 100
room_playlist_limit = 50
room_action_log_limit = 500
playlist_import_max_items = 50

[auth]
password_min_length = 12
local_auth_enabled = true
allow_anonymous = true
# OIDC is enabled when issuer, client id, secret and redirect URL are set.
oidc_issuer = "https://id.example/"
oidc_client_id = "bakawatch"
oidc_client_secret = "from-a-secret-store"
oidc_redirect_url = "https://watch.example/api/auth/oidc/callback"  # the callback route

[telemetry]
log_filter = "info,bakawatch=debug"
otel_exporter_otlp_endpoint = "http://otel-collector:4318"
otel_service_name = "bakawatch"

[api]
public_domain = "https://watch.example"
embed_frame_ancestors = "https://portal.example"
```

Keep secrets out of files you commit. `oidc_client_secret` and
`database_url` are better set through the environment or a `.env` file that
is not in version control.

## Egress and outbound media

The binary starts an in-process HTTP egress proxy on `MEDIA__EGRESS_LISTEN`.
Media fetches, yt-dlp, and ffmpeg/ffprobe send their traffic through it. The
proxy:

- accepts `CONNECT` for HTTPS and absolute-form `GET`/`HEAD` for plain HTTP;
- guards every target against private, loopback, link-local, and metadata
  addresses, unless `MEDIA__PROXY_ALLOW_PRIVATE_HOSTS` lists it;
- dials the checked address (the name is not resolved again) when there is no
  upstream;
- forwards to `MEDIA__HTTP_PROXY` / `MEDIA__HTTPS_PROXY` when an upstream is
  set, which resolves the name itself.

Known limits, in `docs/configuration.md`: ffmpeg sends loopback destinations
directly, and with an upstream the upstream resolves names. The OIDC client
does not use the egress.

## Development

```sh
scripts/gate.sh                 # check, tests, fmt, clippy (default and
                                # no-default-features), generated-docs check
cd web && pnpm run check        # biome + eslint
cd web && pnpm test             # vitest
```

Integration tests need a live Valkey; see `scripts/test-suite.sh`. The
generated API and WebSocket client types come from `src/docs/*.yaml`:
`cd web && pnpm run gen:api && pnpm run gen:ws-client`.

## Documentation

- `docs/configuration.md`: loading layers, old-to-new environment names, egress
  details.
- `docs/data-model.md`: the room record and its storage split.
- `docs/telemetry.md`: logs and traces.
- `docs/crate-dependencies.md`: the crate layout.

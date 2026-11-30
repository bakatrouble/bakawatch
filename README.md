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
and `ffprobe`, and bun 1.4.5 for the web app.

```sh
# Valkey on localhost:6379, then:
cargo run -- serve --valkey-url redis://127.0.0.1:6379

# Web app (dev server; debug builds of the binary reverse-proxy it):
cd web && bun install && bun run dev
```

`./config.toml` in the working directory is read when it exists (copy
`bakawatch.example.toml` there); `--config`/`BAKAWATCH_CONFIG` names another
file, and no `.env` file is read unless `--env-file` names it.

## Configuration reference

### How settings are loaded

Settings come from five layers, highest first:

1. **Command-line flags**: `bakawatch [serve] --port 3000`.
2. **Environment variables**.
3. **A `.env` file**, read only when named with `--env-file <path>` or
   `BAKAWATCH_ENV_FILE`. Values are literal; no `${VAR}` expansion.
4. **A TOML file**: `./config.toml` in the working directory when it exists,
   or the file named with `--config <path>` or `BAKAWATCH_CONFIG`.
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
| `jellyfin` | `MEDIA__JELLYFIN_BASE_URL` + `MEDIA__JELLYFIN_API_KEY` (one server) | none (keys stay out of argv) | empty | Jellyfin servers as `[[media.jellyfin]]` tables with `base_url` and `api_key`. Pasted item, Download and stream links on them play through the relay; keys stay server-side. Configured hosts join the private-host allowlist. |
| `sponsorblock_base_url` | `MEDIA__SPONSORBLOCK_BASE_URL` | none | `https://sponsor.ajay.app` | SponsorBlock API base for YouTube items; segments are drawn on the room seekbar and skipped server-side. Empty turns the fetch off. |

#### `[realtime]`: rooms and imports

| TOML | Environment | Flag | Default | Notes |
| --- | --- | --- | --- | --- |
| `temp_room_sweep_interval_secs` | `REALTIME__TEMP_ROOM_SWEEP_INTERVAL_SECS` | `--temp-room-sweep-interval-secs` | `600` | 60..=86400 s. |
| `youtube_iframe_default` | `REALTIME__YOUTUBE_IFRAME_DEFAULT` | `--youtube-iframe-default` | `false` | Play YouTube items through the official IFrame Player API by default. |
| `room_participants_limit` | `REALTIME__ROOM_PARTICIPANTS_LIMIT` | `--room-participants-limit` | `100` | 1..=100. |
| `room_playlist_limit` | `REALTIME__ROOM_PLAYLIST_LIMIT` | `--room-playlist-limit` | `50` | 1..=200 items. |
| `room_action_log_limit` | `REALTIME__ROOM_ACTION_LOG_LIMIT` | `--room-action-log-limit` | `500` | 1..=1000 entries. |
| `playlist_import_max_items` | `REALTIME__PLAYLIST_IMPORT_MAX_ITEMS` | `--playlist-import-max-items` | `50` | Entries enumerated per import preview. |
| `resolve_queue_delay_ms` | `REALTIME__RESOLVE_QUEUE_DELAY_MS` | `--resolve-queue-delay-ms` | `5000` | 0..=60000 ms. Minimum gap between the starts of two lazy-item resolves across all rooms; 0 turns the pacing off. |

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
| `trusted_proxies` | `API__TRUSTED_PROXIES` | `--trusted-proxies` | empty | Reverse proxies (CIDRs, comma-separated) whose `X-Forwarded-For` sets the client address for rate limits, the login throttle and the local-media viewer binding. Empty trusts no proxy. |

### Environment-only settings

These are read directly from the environment, outside the layered config:

| Variable | Purpose |
| --- | --- |
| `BAKAWATCH_CONFIG` | Same as `--config`. |
| `BAKAWATCH_ENV_FILE` | Same as `--env-file`. |
| `WEB_DEV_URL` | Debug builds: the Vite dev server the binary reverse-proxies. |
| `THUMBNAIL_CACHE_DIR` | Directory for the thumbnail disk cache. |

### Example TOML

[`bakawatch.example.toml`](bakawatch.example.toml) covers every setting, with
comments and defaults. Copy it, edit the copy, and pass it with `--config`:

```sh
cp bakawatch.example.toml bakawatch.toml
cargo run -- serve --config bakawatch.toml
```

A short excerpt:

```toml
[store]
valkey_url = "redis://valkey:6379"          # required
database_url = "sqlite://data/bakawatch.db"

[media]
proxy_allow_private_hosts = ["nas.lan", "10.0.0.0/24"]

[[media.jellyfin]]                          # key: set MEDIA__JELLYFIN_API_KEY instead
base_url = "https://jellyfin.home.example"
api_key = "from-a-local-file-only"

[auth]
oidc_issuer = "https://id.example/"         # all four oidc_* values enable OIDC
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

The repository scripts (`scripts/*.py`) run through [mise](https://mise.jdx.dev)
tasks, which call `uv run --script`; `uv` installs the scripts' dependencies
(the `sh` library) on first use. `uv` must be on `PATH`.

```sh
mise run gate                    # check, tests, fmt, clippy (default and
                                 # no-default-features), generated-docs check
mise run test -- -p bakawatch-ratelimit   # extra args go to cargo nextest
mise run layout                  # layout rules (scripts/check-layout.py)
cd web && bun run check         # vp fmt, vp lint, oxlint-tailwindcss-vue, tsrs typecheck
cd web && bun run test              # vitest
```

Integration tests need a live Valkey; `mise run test` starts a kevy of its own
(`scripts/test-suite.py`). The generated API and WebSocket client types come
from `src/docs/*.yaml`: `cd web && bun run gen:api && bun run gen:ws-client`.

### Web end-to-end tests

`mise run e2e` (`scripts/web-e2e.py`) is the whole suite: it builds the debug
binary, owns a kevy instance through `scripts/test-suite.py --exec`, and runs
Playwright (`web/playwright.config.ts`) against the debug server with the Vite
dev server behind it. Playwright starts three processes itself: a local media
fixture host (`web/e2e/support/fixture-server.js`, which generates the clips
with ffmpeg), Vite, and the debug server with a throwaway SQLite database. It
also bootstraps a site admin through `bakawatch admin create`.

```sh
mise run e2e                             # everything, headless Chromium
mise run e2e -- presence                 # filter by spec file/text
env E2E_NETWORK=1 mise run e2e           # adds the @network specs (real internet)
```

No test uses the internet by default: media comes from the fixture host on
`127.0.0.1`.

The run starts in a private network namespace that holds only loopback
(`unshare -rn`), so host network changes (containers starting and stopping,
DHCP renewals) cannot reach the browser as `net::ERR_NETWORK_CHANGED`. Set
`E2E_NETNS=0` to run in the host namespace; the script does that by itself
when `unshare` cannot create a user namespace. Ports are overridable when the defaults are taken:
`env E2E_APP_PORT=4320 E2E_VITE_PORT=5320 E2E_FIXTURE_PORT=4420 KEVY_TEST_PORT=6420 mise run e2e`.

The suite needs `@playwright/test` (a dev dependency, pinned to the version
whose Chromium build is installed) and its browsers:
`cd web && bun x playwright install chromium`.

## Documentation

- `docs/configuration.md`: loading layers, old-to-new environment names, egress
  details.
- `docs/data-model.md`: the room record and its storage split.
- `docs/telemetry.md`: logs and traces.
- `docs/crate-dependencies.md`: the crate layout.

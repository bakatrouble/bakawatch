# Configuration (egress)

The server builds its settings from ordered layers with `rune-config`.
Precedence, highest first:

1. **command-line flags** (`bakawatch [serve] --port 3000`),
2. **environment variables**,
3. **the `.env` file**, only when selected with `--env-file <path>` or
   `BAKAWATCH_ENV_FILE`,
4. **the TOML file**: `--config <path>`, `BAKAWATCH_CONFIG`, or `./config.toml`
   in the working directory when that file exists,
5. **built-in defaults**.

Only `./config.toml` is picked up on its own: with no `--config` and no
`BAKAWATCH_CONFIG`, the working directory's `config.toml` is used when it is
there, and nothing is read when it is not. The `.env` file is never read
without `--env-file`/`BAKAWATCH_ENV_FILE`. A file that is selected or found
must parse; a bad value is reported with the layer it came from and the key,
for example `environment variable STORE__VALKEY_URL: ...` or
`project file /etc/bakawatch.toml: \`store.valkey_url\`: ...`.

## Names

Each setting belongs to the crate that owns it, in a section:

| Section | Owning crate | TOML | Environment | Flag |
| --- | --- | --- | --- | --- |
| (top level) | root | `port = 3000` | `PORT` | `--port` |
| `store` | `bakawatch-store` | `[store] valkey_url` | `STORE__VALKEY_URL` | `--valkey-url` |
| `media` | `bakawatch-media` | `[media] ytdlp_bin` | `MEDIA__YTDLP_BIN` | `--ytdlp-bin` |
| `media` (egress) | `bakawatch-egress` | `[media] egress_listen` | `MEDIA__EGRESS_LISTEN` | `--egress-listen` |
| `realtime` | `bakawatch-realtime` | `[realtime] room_playlist_limit` | `REALTIME__ROOM_PLAYLIST_LIMIT` | `--room-playlist-limit` |
| `auth` | `bakawatch-auth` | `[auth] oidc_issuer` | `AUTH__OIDC_ISSUER` | `--oidc-issuer` |
| `telemetry` | `bakawatch-telemetry` | `[telemetry] log_filter` | `TELEMETRY__LOG_FILTER` | `--log-filter` |
| `api` | `bakawatch-api` | `[api] public_domain` | `API__PUBLIC_DOMAIN` | `--public-domain` |

Environment names are the TOML path in upper case, with `__` between the
section and the key. `PORT` is the only top-level setting. Flag names did not
change.

## Old-to-new environment names

Every environment variable was renamed. Update deployment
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
| `BAKAWATCH_LOG` | `TELEMETRY__LOG_FILTER` |
| `PUBLIC_DOMAIN` | `API__PUBLIC_DOMAIN` |
| `EMBED_FRAME_ANCESTORS` | `API__EMBED_FRAME_ANCESTORS` |

The OpenTelemetry settings (`OTEL_EXPORTER_OTLP_ENDPOINT`, `OTEL_SERVICE_NAME`) no
longer exist: telemetry goes to Sentry, see [telemetry.md](telemetry.md).

New: `BAKAWATCH_CONFIG` (same as `--config`) and
`BAKAWATCH_ENV_FILE` (same as `--env-file`).

New: `MEDIA__EGRESS_LISTEN` (`[media] egress_listen`, flag
`--egress-listen`). The three proxy values keep their names but changed
meaning: they are the upstream the in-process egress forwards to, not the
proxy the HTTP clients read.

Not part of the layered config, and therefore unchanged: `WEB_DEV_URL` (read
by the debug-build SPA bundle), `THUMBNAIL_CACHE_DIR` (thumbnail disk cache),
and the test-only `VALKEY_TEST_URL` / `BAKAWATCH_TEST_POSTGRES_URL`. Without
`VALKEY_TEST_URL` the live-Valkey tests start a Valkey container through
Docker (`crates/test-valkey`).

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
# In-process egress proxy bind (loopback only; port 0 = any free port).
egress_listen = "127.0.0.1:0"
# Upstream the egress forwards CONNECT tunnels to (optional).
http_proxy = "http://proxy:3128"
https_proxy = "http://proxy:3128"
# Hosts the egress dials directly, bypassing the upstream.
no_proxy = ".internal.example,printer.lan"
# A list is a TOML array; the environment form is comma-separated.
proxy_allow_private_hosts = ["jellyfin.lan", "192.168.1.20", "10.0.0.0/24"]

# Jellyfin servers (a list of tables). Keep api_key out of committed files;
# MEDIA__JELLYFIN_API_KEY is the usual place for it.
[[media.jellyfin]]
base_url = "https://jellyfin.home.example"
api_key = "from-a-local-file-only"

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
  `true`/`false` clap's parser accepted before the rename: `.env` files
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

## Egress proxy

Media fetches and yt-dlp never talk to the internet directly. The binary
starts an in-process HTTP **CONNECT** proxy on `MEDIA__EGRESS_LISTEN`
(loopback only; a non-loopback value is refused at startup, and port `0`
picks a free port), records its address, and builds every media HTTP client
with `.no_proxy()` plus an explicit proxy to it. yt-dlp gets the same address
through its proxy setting. Ambient `HTTP_PROXY`/`NO_PROXY` variables (both
cases, and `ALL_PROXY`) have no effect on this path. The OIDC client stays
direct.

The guard is the same SSRF policy as before, applied in the egress:

- A hostname listed in `MEDIA__PROXY_ALLOW_PRIVATE_HOSTS` skips the
  resolved-IP check (full whitelist by hostname). It is still resolved,
  because a connection needs an address.
- Any other hostname is refused when **any** resolved address is blocked,
  unless an IP/CIDR allowlist entry covers that address. Literal IP targets
  go through the same rule.
- Metadata addresses (`169.254.169.254`) and metadata hostnames are always
  refused, even when an entry names them.

The proxy accepts two request forms. HTTPS arrives as `CONNECT`. Plain HTTP
arrives as an absolute-form `GET` or `HEAD` (`http://host/path`), which ffmpeg
sends for `http://` inputs; the egress forwards it after the same guard, in
origin form with `Connection: close`, and streams the response back. Any other
method is refused (`405`). An absolute `https://` GET is refused (`400`); it
must use CONNECT. Each request, including every redirect, is guarded on its
own. The egress dials one of the checked addresses and pins the connection:
the name is never resolved a second time.

Plain HTTP follows the same upstream rule as CONNECT. When an upstream proxy
is configured for the port and the host is not in `MEDIA__NO_PROXY`, the
absolute-form request goes to the upstream unchanged, with its
`Proxy-Authorization` when the URL carries credentials. The upstream resolves
the name, so the address pin does not apply on this path; the guard still
resolves and refuses blocked names first, the same residual gap as CONNECT.
An unreachable or failing upstream returns `502`.

`MEDIA__HTTP_PROXY` and `MEDIA__HTTPS_PROXY` are the **upstream** the egress
forwards CONNECT tunnels to (not the proxy the HTTP clients read). A 443
target uses `MEDIA__HTTPS_PROXY` first, anything else `MEDIA__HTTP_PROXY`
first, and each falls back to the other. Only `http://` upstream URLs
(`http://[user:password@]host:port`, userinfo sent as Basic auth) are
supported; an `https://` upstream fails startup instead of speaking
plaintext to a TLS port.

`MEDIA__NO_PROXY` is a comma-separated host list the egress dials directly,
bypassing the upstream: `*` matches everything, a bare entry matches the host
and its subdomains, a `.`-prefixed entry matches subdomains only. A `:port`
on an entry is ignored (the decision is per host).

With an upstream configured, the upstream resolves the target name, so the
address pin does not apply on that path: the guard still resolves and
refuses blocked names, but the upstream's own resolution is the one that
connects. That residual gap is the cost of an upstream proxy and is accepted
here.

ffmpeg and ffprobe fetch remote URLs themselves, so they are routed through
the egress with `-http_proxy` when the egress runs in this process. Their
plain-HTTP and HTTPS reads then go through the same guard, pin, and upstream
rules as media fetches. The URL is SSRF-checked before either runs, and the
egress checks again on every request, including redirects.

Two limits apply:

- ffmpeg sends loopback destinations (`127.0.0.0/8`, `localhost`) directly,
  bypassing `-http_proxy`. Only non-loopback targets go through the egress.
- With an upstream configured, the upstream resolves the name, so the address
  pin does not apply on that path (the same residual gap as above).

The duration probe also passes `-probesize 5M`, `-analyzeduration 5000000`
(µs), `-timeout`, and `-protocol_whitelist http,https,tls,tcp`, plus
`httpproxy` when the egress is used, because ffmpeg opens HTTPS through a
proxy with that internal protocol.

## Jellyfin links

A pasted Jellyfin link on a configured server plays as one transcoded item
through the relay. Configure each server with `[[media.jellyfin]]` in TOML
(`base_url`, `api_key`), or with the single-server env pair
`MEDIA__JELLYFIN_BASE_URL` + `MEDIA__JELLYFIN_API_KEY` (both or neither).
There is no flag form: a key on the command line shows in process listings.

Startup validation checks each entry: `base_url` must be an absolute http or
https URL with no credentials, query, or fragment; `api_key` must not be
empty; base URLs must be unique. A bad entry stops startup, and the message
names the entry index, never the key. The keys are sent as the `ApiKey` query
parameter (Jellyfin 12.4 rejects `api_key`).

Accepted links, per configured host:

- item page: `<base>/web/#/details?id=<itemId>`;
- Download: `<base>/Items/<itemId>/Download`;
- stream: `<base>/Videos/<itemId>/...`.

Any `ApiKey` in a pasted URL is dropped. The item stores the key-free item
page link as its `sourceUrl`. A key-carrying link on a configured server in
another shape is refused. Movie, episode, video and audio items resolve to one
playable item; the playable URL is the minted `/api/media/proxy/{token}`. The
master playlist URL, with the key, lives only in the proxy token record.

Series and season links are collections, not single items. Pasted
into the Media URL field, they open the playlist preview instead of adding
an item (the REST add answers `playlist_preview_required`). The preview lists
the episodes through `GET /Shows/{seriesId}/Episodes` (with `SeasonId` for a
season), in season then episode order. A series lists its specials (season 0)
last; a season link lists its season as is. Each entry is titled
`SxxEyy – Name`, carries its runtime, and links to the episode's key-free item
page, so an import adds plain items that resolve lazily. The new queue head
resolves right after the import (it is the item that plays next); the entries
behind it resolve when the queue advances onto them. Episodes the
server lists as virtual (missing from disk) stay in the preview, unavailable.
The preview cap (`playlist_import_max_items`) applies, and the result carries
`truncated` and `totalCount`. A Movie or Episode link given to the preview
answers `not_a_playlist`.

A configured Jellyfin host joins the private-host allowlist automatically, so
a Jellyfin server on a private address needs no `proxy_allow_private_hosts`
entry. The configured hosts are the only addresses this rule adds.

Tracks, read from the chosen media source's streams:

- audio: every audio stream is an `audioTracks` entry. Each names its own
  transcoded master with `AudioStreamIndex`, and a viewer's pick swaps to that
  source (stored per viewer as `audioTrackId`, never room state). The default
  is the flagged stream, else the first.
- subtitles: text streams (srt, subrip, ass, ssa, vtt, webvtt) are
  `textTracks` served as WebVTT by Jellyfin. ASS styling is lost in that
  conversion. Image streams (PGS, VobSub, DVB) are not burned in; their labels
  are listed in `unavailableTextTracks` on the item.
- every track URL carries the key and is minted before it is stored.

## SponsorBlock segments

YouTube items can carry SponsorBlock segments (sponsor, self-promo, intro,
outro, ...): they are drawn on the room seekbar and the room skips the
categories it is set to skip, server-side, so every viewer skips together.
The room's SponsorBlock switch and per-category modes (Skip / Show only / Off)
live in Room settings, owner-only.

Segments come from the SponsorBlock `skipSegments` API by YouTube video id,
fetched once per item at resolve time through the media egress with a 5 s
timeout. The base URL is configuration and defaults to the public API
(`https://sponsor.ajay.app`):

- env: `MEDIA__SPONSORBLOCK_BASE_URL`;
- TOML: `sponsorblock_base_url` under `[media]`.

There is no flag form: the base URL is a deployment setting. An empty value
turns the fetch off.

The request is `<base>/api/skipSegments?videoID=...&categories=...&actionType=skip`,
so a base with a path prefix keeps it. An empty or invalid base means no
fetch at all and every item plays as before; a failed fetch, a non-YouTube
source, or an unknown body shape also just leaves the item without segments.
Only `skip` actions in the eight known categories are kept, clamped to the
item duration, sorted, and capped at 100 per item.

## Client IP behind a reverse proxy

Rate limits, the login throttle and the local-media viewer binding all key on
one client address, resolved by `ClientIpExtractor::resolve`
(`crates/ratelimit/src/keys.rs`). The socket peer is the client unless the peer
is inside `[api] trusted_proxies`. Then the leftmost `X-Forwarded-For` entry is
the client, and a missing or unparseable entry fails closed.

```toml
[api]
trusted_proxies = ["172.18.0.0/16"]
```

`API__TRUSTED_PROXIES` takes the same list, comma-separated; `--trusted-proxies`
takes it as a flag. Entries are CIDRs or bare addresses. A malformed entry stops
startup. The proxy must overwrite `X-Forwarded-For` with the address it sees,
not append to a header the client sent; otherwise a client can choose its own
leftmost entry.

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
secret-looking keys plus the URL-valued ones. `MEDIA__JELLYFIN_API_KEY` and the
`media.jellyfin` list (which holds keys) are hidden the same way; the summary
shows only the server count.

# bakawatch

Watch videos together. Rooms share a playlist, and the server keeps every
participant's playback in step.

![bakawatch room](docs/assets/screenshot_compressed.webp)

- Media URLs resolve on the server (yt-dlp, direct streams); thumbnails and
  durations come from ffmpeg.
- All outbound media traffic goes through an in-process egress proxy that
  blocks private and metadata addresses.

## Quick start

Requires Docker with Compose.

```sh
docker compose up
```

The app is at `http://127.0.0.1:3000` (`WEB_PORT` changes the host port).
Compose starts Valkey and sets `STORE__VALKEY_URL` for the app. Other settings
come from an optional `.env` file; start from `.env.example`.

Create an account:

```sh
docker compose exec web bakawatch admin create <username>
```

## Configuration

Settings load from, highest first: command-line flags, environment variables,
a `.env` file (only with `--env-file`), a TOML file (`./config.toml`, or
`--config`), then defaults.

Each setting has a TOML key, an environment variable, and a flag, for example
`media.ytdlp_bin` / `MEDIA__YTDLP_BIN` / `--ytdlp-bin`.

- [`bakawatch.example.toml`](bakawatch.example.toml) lists every setting with
  its default.
- [`docs/configuration.md`](docs/configuration.md) explains the loading rules
  and the egress proxy settings.

Keep secrets such as `auth.oidc_client_secret` out of files you commit; set
them through the environment.

## Running from source

Requires Rust (stable, edition 2024), a Valkey server, `yt-dlp`, `ffmpeg` and
`ffprobe`, and bun 1.4.5.

```sh
# Valkey on localhost:6379, then in two terminals:
cd web && bun install && bun run dev          # Vite dev server on :5173
cargo run -- serve --valkey-url redis://127.0.0.1:6379
```

Debug builds proxy the web app to the Vite dev server.

## Development

```sh
mise run gate                              # all project checks
mise run test -- -p bakawatch-ratelimit    # Rust tests (starts its own Valkey)
mise run e2e                               # Playwright suite, headless Chromium
cd web && bun run check && bun run test    # web lint, types and unit tests
```

Integration tests need a live Valkey; `mise run test` starts one. The end-to-end
suite runs against a local media fixture, not the internet. See
[`docs/`](docs) for the data model, telemetry and crate layout.

## Project layout

| Path | Contents |
| --- | --- |
| `src/` | Binary: configuration, CLI, startup. |
| `crates/` | Rust libraries: API, realtime, media, store, auth, schema. |
| `web/` | Vue web app and its packages. |
| `docs/` | Architecture and configuration reference. |
| `scripts/` | Gate, test and e2e runners. |

## License

GPL-3.0-only. See [LICENSE](LICENSE).

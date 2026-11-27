---
name: bakasync-style
description: Project style and conventions for bakasync (Rust workspace crates, Vue/TypeScript web app, SQL migrations, generated wire and docs, tests, commits). Use before writing or reviewing any change in this repo, and when deciding where code, tests, docs or a migration belong.
---

# bakasync style guide

Every rule here is enforced by a config, a script, a hook, or a documented
decision in the repo. Where a rule has no enforcement, it says so. The sources
are `Cargo.toml`, `clippy.toml`, `web/biome.json`, `web/eslint.config.js`,
`.pre-commit-config.yaml`, `mise.toml`, `scripts/check-layout.py`,
`scripts/gate.py`, and the architecture pages under `docs/architecture/`.

## 1. Layout of the repo

- Rust crates live in `crates/<name>/`. The crate names use the `bakawatch-`
  prefix (directory `crates/<name>`, package `bakawatch-<name>`). The app was
  rebranded to bakawatch; the repo directory is still `bakasync`.
- Layers: `schema` (wire and DTO shapes), `store` (every Valkey and SQL call),
  `realtime` (room engine logic), `api` and `ws` (transport and schema only),
  `auth`, `media`, `egress`, `ratelimit`, `telemetry`. Root binary in `src/`.
- Engine logic does not go in `api` or `ws`. Valkey and SQL calls do not go
  outside `store`. Business rules do not go in the store.
- Web app: `web/`. Generated code is never edited by hand (see section 7).

## 2. Rust

### Lints and checks

- Workspace lints (`Cargo.toml`): `unsafe_code = "forbid"`; `unwrap_used`,
  `expect_used`, `dbg_macro`, `todo`, `unimplemented` are warnings; pedantic is
  on, with `doc_markdown`, `missing_errors_doc`, `missing_panics_doc` allowed.
- `clippy.toml` allows `unwrap`, `expect`, `panic` and `dbg!` in tests only.
- `cognitive_complexity` threshold is 15. Keep one log per helper, since each
  tracing event adds several points.
- `allow_attributes_without_reason` is a warning. Every `#[allow(...)]` needs
  `reason = "..."`, and the reason must say why, not repeat the lint name.
- Commands: `cargo fmt --all -- --check`, and
  `cargo clippy --workspace --all-targets -- -D warnings`. Both run in the
  pre-commit hook, so a commit fails on any warning.
- Default library behaviour first. Do not add a workaround for a library that
  has a documented default.

### Module layout

- A folder with submodules uses `foo/mod.rs`. The repo has 110 `mod.rs` files
  and clippy passes with them, so this is the layout to use.
- A folder that holds only `mod.rs` is not allowed. Fold it into `foo.rs` or
  give it real submodules. `scripts/check-layout.py` enforces this, against
  the baseline in `scripts/layout-baseline.txt`. The baseline may only shrink.
- No `#[cfg(test)]` under any `src/` directory. Unit tests live in
  `crates/<name>/tests/unit/`, and integration tests in `crates/<name>/tests/`.
- Test helpers live with the tests, not in production `src/`. The store is the
  exception: it exposes its environment helpers behind the `test-helpers`
  feature, which the dev-dependencies enable.
- No compatibility re-exports or facades. Callers import from the real module
  path. Re-exports for short paths are allowed in the `schema` crate only.

### Size

- Soft cap of 400 lines per non-generated `.rs`, `.vue` and `.ts` file.
  Generated files, `docs/`, and migration files are exempt.
- Known files over the cap, to split when next touched: `crates/store/src/repos/live/cas.rs` (529),
  `crates/store/src/sql/contract/checks.rs` (429), `web/src/pages/Room.vue` (405).
  Do not add to them.

### Store boundary

- All Valkey and SQL operations live in `crates/store`. The store has one outer
  `Store` with repo structs as fields. The repos implement the traits; the
  `Store` type does not.
- Repos hold both the Valkey cache and the SQL store. Startup fails without
  either.
- SeaORM `Model`s are store-internal. The durable record is an aggregate, and
  the mapping between rows and the record lives in
  `crates/store/src/sql/room_rows.rs`. Other crates never see a `Model`.
- Row conversions are methods on the entities (`from_record`, `into_record`,
  and similar), not free functions.

### Logging, errors and time

- Logs use `tracing`. Redact user data with the telemetry `redact` helpers
  before logging. Do not log secrets, tokens or passwords.
- Durable instants are `time::OffsetDateTime` and serialise as RFC 3339.
  Playback, presence and TTL values stay integer milliseconds.
- Each crate has its own error type. Errors are not merged into one global enum.

### Tests

- Integration tests run against a live Valkey (`VALKEY_TEST_URL`). Tests never
  use fakes or in-memory stand-ins for the store.
- Run the tests with `mise run test -- -p <crate>` (nextest arguments follow
  `--`). Do not call `scripts/test-suite.py` directly.
- Do not share `CARGO_TARGET_DIR` between worktrees.
- Do not run `scripts/gate.py` (`mise run gate`) unless the user asks for it.

## 3. SQL migrations

- One file per migration, in `crates/store/src/sql/migration/`. Never a folder.
- Never edit a migration that has run. Write a new one.
- Migrations convert existing rows. They do not import existing Valkey data.
- Column types are the database-native types, using SeaORM built-ins.
- The migration files are exempt from the 400-line cap.

## 4. Wire schema and generated docs

- The wire and SQL schemas may change for any reason. All producers and
  consumers are in this repo, so a schema change updates the web client in the
  same commit.
- The docs comparison reads `git show HEAD:src/docs/*.yaml`. A schema change
  therefore needs the regenerated `src/docs/*.yaml` committed in the same
  commit. `cargo build` regenerates them through `build.rs`.
- Prefer a generator placeholder over patching generated output.
- Regenerate the web types with `bun run gen:api` and `bun run gen:ws-client`
  in `web/`. Use `bun`, not `npm`: npm fails the Bun engine check.
- Typed WebSocket outbound: `FanoutEvent.value` is a `ServerMessage`. Emitters
  build a variant. `Value` stays only for yt-dlp statistics and the inbound
  join frame.
- Do not validate JSON key order.

## 5. Web app (Vue, TypeScript)

### Formatting and lint

- Biome (`web/biome.json`): 4-space indent, line width 100, single quotes,
  semicolons always, trailing commas everywhere. Biome does script and style
  linting and all formatting.
- ESLint runs only the Vue rules Biome does not cover (template casing, SFC
  block order) and the Tailwind class rules, which are warnings.
- TypeScript is `strict`.
- Check with `bun run check` in `web/` (Biome CI plus ESLint). Also run
  `bun run test` (vitest) and `bunx vue-tsc --noEmit` for changed code.
- Icon-only buttons carry `aria-label`.

### Structure and tests

- Test files sit next to the source as `*.test.ts`.
- Tests drive the public entry point that production calls: a composable, a
  store, or a module export used by the app. Do not export helpers only so a
  test can reach them. Keep helpers unexported.
- Subagent-written tests must not delete existing tests. Check the diff.
- Time from the server is RFC 3339, parsed with `web/src/utils/instant.ts`.
- Errors shown to the viewer go through `reportUiError`
  (`web/src/telemetry/ui-error.ts`). It logs a `console.error` line with the
  trace id, so a screenshot of the console is enough to find the trace.

## 6. Scripts and tooling

- Python tools are PEP 723 scripts that run through `uv run --script`.
  They use the `sh` library. Run them through mise: `mise run test`,
  `mise run e2e`, `mise run gate`, `mise run layout`.
- Do not `python3 scripts/x.py` for the PEP 723 scripts. They need `uv run`.
- Git hooks run `cargo fmt`, clippy, the layout check and the task-id check.
- The yt-dlp fork is pinned in `Cargo.toml`. After a fork change, rebuild and
  run `cargo update -p yt-dlp`.

## 7. Docs

- `docs/architecture/` describes the code. Update the matching page in the same
  commit as the code change. Layout: `rust/<crate>`, `web`, `workers`, `flows`.
- Keep docs in step with code. Do not put tracker task ids in code or docs.
- Pages with a "Conventions used" section define the reading conventions for
  that folder. Read them before editing a page there.

## 8. Commits

- Commit when a task is done. Do not leave finished work uncommitted.
- Subject: imperative, no prefix, no trailing period, under about 72 characters.
  Example: `Move the ffmpeg child process into a crate::ffmpeg module`.
- Body: say what changed and why, wrapped at about 72 columns.
- Never put tracker task ids (`SYNC-nnn`) in committed text. The task-id hook
  rejects them.
- Migrations, the generated `src/docs/*.yaml`, and the web generated types go
  in the same commit as the schema change that needs them.

## 9. Checklist before committing

1. `cargo fmt --all -- --check` and clippy with `-D warnings` pass.
2. Any `#[allow]` has a reason.
3. No new file is over 400 lines, and no folder holds only `mod.rs`.
4. Changed store code keeps Valkey and SQL calls inside `crates/store`.
5. Any schema change is paired with regenerated `src/docs/*.yaml`, web types, and the architecture page.
6. Web: `bun run check` and vitest pass.
7. No `SYNC-nnn` in committed text.

# Unused code inventory

Verified inventory of code with no production consumer, grouped by crate and web area. It extends the "Unused code" section of [findings.md](findings.md) and the per-area pages under `docs/architecture/`.

Method: every `pub`/`pub(crate)` item in `crates/*/src`, `src/`, `tests/` and `benches/` was extracted and each name was searched with ripgrep over the workspace (excluding `target/`, `.git/`, `web/node_modules/`, generated web code). References were classified as production code, test/bench code, import/re-export, comment, or string. Class (a) means no reference anywhere; (b) means referenced only by tests, benches or test helpers; (c) means referenced only from other unused code (web: the export is used only inside its defining module). Items that oas-forge consumes from doc comments, serde consumes from string attributes, or `format!` captures were treated as live and are listed under Uncertain.

Re-verified after the ResolveLease/AirPlay/exposure pass, the removal of the three unused WS messages, the `apply_seek` and `AllowListError::Empty` removals, and the ownership-succession and narrow-settings-menu work: every remaining row was checked again with ripgrep. File:line values are current. Rows whose item was removed, or now has a production caller, were dropped. Classes were recomputed from the current reference counts. Web rows were checked against `web/src` and `web/e2e` (generated code excluded; barrel re-exports count as no use).

## Web — exported symbols never imported

Evidence for every row: the declaration is exported, but no file under `web/src` (generated code excluded) imports or otherwise consumes it. Class (a) has no reference even in tests; (b) is referenced only by `*.test.ts`. Each declaration was checked with ripgrep over `web/src` and `web/e2e`; barrel re-exports count as no use.

### Composables (`web/src/composables`)

| Item | Kind | File:line | Class | Evidence | Suggested action |
| --- | --- | --- | --- | --- | --- |
| `ActionPayloadMap` | interface | web/src/composables/actionLogParse.ts:28 | b | exported and used inside the module; only `actionLogLabel.test.ts` imports it | keep if the typed action map is deliberately tested; otherwise stop exporting |
| `KnownAction` | type | web/src/composables/actionLogParse.ts:53 | b | exported and used inside the module; only `actionLogLabel.test.ts` imports it | keep if the typed action map is deliberately tested; otherwise stop exporting |
| `UnknownActionLogEntry` | interface | web/src/composables/actionLogParse.ts:101 | b | exported and used inside the module; only `actionLogLabel.test.ts` imports it | keep if the typed action map is deliberately tested; otherwise stop exporting |

## Summary

| Area | Class a (unused anywhere) | Class b (tests only) | Class c (unused-code-only / internal-only) |
| --- | --- | --- | --- |
| Rust | 0 | 0 | 0 |
| Web exported symbols | 0 | 3 | 0 |
| **Total** | **0** | **3** | **0** |

## Uncertain items

- `THUMBNAIL_WIDTH`: ripgrep of stripped code shows no reference, but `format!("scale={THUMBNAIL_WIDTH}:-1")` uses inline capture at `crates/media/src/thumbnail/mod.rs:215`; it is live.
- `opt_string_lenient`, `opt_finite_lenient`, `opt_bool_lenient`, `tri_state::opt_opt`: appear unused to identifier analysis but are named by `#[serde(deserialize_with = "...")]`; live.

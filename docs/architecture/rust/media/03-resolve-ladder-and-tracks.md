# Resolve: ladder, pairing, and track builders

Files: `crates/media/src/resolve/ladder.rs`, `paired_hls.rs`, `audio_lang.rs`,
`audio_tracks.rs`, `captions.rs`, `track_order.rs`, `chapters.rs`.

| File | Owns | Depends on |
| --- | --- | --- |
| `ladder.rs` | `Selectable`, ladder constants, yt-dlp `-f`/`-S` args | `crate::resolve::MediaStream`, `crate::ytdlp::FormatInfo` |
| `paired_hls.rs` | `paired_anchor`, `apply_paired_master`, `MasterVariant`, `parse_master_playlist` | `audio_tracks` (`is_pairable_audio`, `ordered_pairable_audio`), `ladder::Selectable`, `crate::model` (`MediaStream`, `PairedAudio`, `PairedHls`, `PairedVideo`, `build_paired_master`), `crate::ytdlp::FormatInfo`, `m3u8-rs`, `thiserror` |
| `audio_lang.rs` | `is_original_audio` | `crate::ytdlp::FormatInfo` |
| `audio_tracks.rs` | `ordered_pairable_audio`, `build_audio_tracks`, pairable/dub predicates | `audio_lang`, `track_order`, `crate::ytdlp::FormatInfo`, `crate::model::AudioTrack` |
| `captions.rs` | `build_text_tracks`, caption wire rules | `track_order`, `yt_dlp::model::caption` (`Extension`, `Subtitle`), `crate::model::{TextTrack, TrackKind, is_youtube_timedtext_url}`, `url` |
| `track_order.rs` | `order_tracks` | none |
| `chapters.rs` | `build_chapters` | `yt_dlp::model::chapter::Chapter`, `bakawatch_schema::room::PlaylistChapter`, `std::time::Duration` |

All functions here are pure. The one parser (`parse_master_playlist`) reads
bytes only.

## `ladder.rs`

The selectable-stream ladder and the yt-dlp format/sort arguments. One
constant drives both, so the `-f`/`-S` selection and the rung filter can never
disagree.

| Item | Value / Signature | Purpose |
| --- | --- | --- |
| `PLAYBACK_MAX_HEIGHT` | `u32 = 1080` | Cap for the ladder and the yt-dlp target |
| `LADDER_HEIGHTS` | `[u32; 4] = [360, 480, 720, 1080]` | Rung heights |
| `ytdlp_selection_args` | `(max_height: u32) -> Vec<String>` | `--no-playlist`, `--no-check-formats`, `-f "bestvideo*[height<={max}]+bestaudio/best[height<={max}]/best"`, `-S "res:{max},codec:h264:vp9:av01,acodec:mp4a:opus,+size,+br"`. Codec preference precedes `+size` because size-first picks the smallest 1080p file (AV1), which many browsers render as black video |
| `ytdlp_format_args` | `(source_url: &str, max_height: u32) -> Vec<String>` | Selection args plus `--dump-single-json` and the URL last; the caller appends nothing |
| `Selectable` | `{ streams: Vec<MediaStream>, default_id: Option<String>, playable_url: String }` | Ladder result: bounded streams, default pick, playable URL (default stream src, else the fallback) |

Private helpers:

| Function | Signature | Rules |
| --- | --- | --- |
| `is_none_codec` | `(Option<&str>) -> bool` | Case-insensitive `none`/`null` |
| `is_missing_codec` | `(Option<&str>) -> bool` | Absent or `is_none_codec` (the crate normalises `"none"` to `None`) |
| `is_adaptive_url` | `(url, ext) -> bool` | ext `m3u8`/`mpd`, or the URL contains `.m3u8`/`.mpd` |
| `nearest_rung` | `(height, cap) -> Option<u32>` | Rung at or below `cap` with the smallest absolute distance |
| `codecs_label` | `(&FormatInfo) -> Option<String>` | `"v,a"`, `"v"`, `"a"`, or `None` |

### `build_selectable`

```rust
pub fn build_selectable(formats: &[FormatInfo], fallback_playable_url: &str,
                        cap_height: u32) -> Selectable
```

Rules, in order:

* Formats without a URL, with an empty URL, or with an already-seen URL are
  skipped.
* Formats with an explicit `none` video or audio codec are skipped (split-AV
  HLS is `paired_hls`'s job).
* HLS/DASH URLs are candidates for the single `Auto` stream. Single-track
  manifests are rejected: `single_track = (video_missing && !audio_missing) ||
  (audio_missing && !master_shaped)`. Audio-only plays black video (YouTube
  itag 233/234); video-only plays silent. True masters (`ext` m3u8/mpd) carry
  no codec metadata and pass.
* Only one adaptive entry. A manifest equal to `fallback_playable_url`
  replaces a non-matching current pick (yt-dlp's own top-level choice wins).
* Progressive formats need a height; heights above `cap_height` are dropped;
  the nearest rung labels the entry (`360p`…). One entry per rung, keeping the
  taller source.
* Order: `Auto` first, then rungs ascending (`BTreeMap` by rung).
* If nothing was found and the fallback URL is non-empty, one `default` stream
  (`label "Default"`, `adaptive = lowercased url contains ".m3u8"`) is added.
* `default_id` and `playable_url` come from the first stream; the URL falls
  back to `fallback_playable_url`.

No side effects, no errors.

## `paired_hls.rs`

YouTube serves separate single-track HLS playlists, so one H.264 video rung per
height is paired with every AAC audio rendition in a generated master. Parsing
uses `m3u8-rs`; nothing here is hand-rolled.

| Item | Signature / Shape | Purpose |
| --- | --- | --- |
| `DEFAULT_AUDIO_CODEC` (private) | `mp4a.40.2` | Codec for renditions whose extract reports none (itags 233/234) |
| `is_none_codec`, `is_missing_codec` (private) | as in `ladder` | Codec presence |
| `is_hls_format` (private) | `(&FormatInfo) -> bool` | ext `m3u8` or URL contains `.m3u8` |
| `is_safe_playlist_url` (private) | `(url) -> bool` | Rejects `"`, `\r`, `\n` (child URLs are quoted into the master) |
| `to_video_rung` (private) | `(&FormatInfo, cap) -> Option<PairedVideo>` | Requires HLS, safe URL, missing audio codec, `avc1.*` video codec, height 1..=cap; sets `bandwidth: 1` |
| `to_audio` (private) | `(&FormatInfo) -> Option<PairedAudio>` | Requires `is_pairable_audio`; codec `mp4a*` or default for absent; label from the note prefix, else language, else `Audio`, 64 chars |
| `pick_paired_hls` | `(formats, cap_height, video_language: Option<&str>) -> Option<PairedHls>` | One rung per height (first yt-dlp-preferred wins because `FormatInfo` carries no bitrate), all pairable audio in `ordered_pairable_audio` order; `None` unless both videos and audios exist; videos sorted tallest first; master generated by `model::build_paired_master` |
| `paired_anchor` | `(&PairedHls) -> (String, MediaStream)` | Anchor = first video rung, else first audio, else empty; returns it plus an `auto` stream pointing at it |
| `apply_paired_master` | `(Selectable, &PairedHls) -> (String, Vec<MediaStream>, Option<String>)` | Pre-mint fold: `auto` stream first, ladder rungs after, anchor URL as playable URL, default id `auto` |
| `MasterVariant` | `{ uri, height: Option<u64>, bandwidth: u64, codecs: Option<String> }` | One parsed variant |
| `HlsParseError` | `enum { NotMaster }` | `"not a parseable HLS master playlist"` |
| `parse_master_playlist` | `(bytes: &[u8]) -> Result<Vec<MasterVariant>, HlsParseError>` | `m3u8_rs::parse_master_playlist_res`; a media playlist parses as a master with zero variants, so a playlist whose variants are all I-frame (or none) is `NotMaster`; I-frame variants are filtered out of the result |

Side effects: none. Errors: `HlsParseError::NotMaster` only.

## `audio_lang.rs`

| Function | Signature | Purpose |
| --- | --- | --- |
| `note_marks_original` (private) | `(&FormatInfo) -> bool` | Format note contains `original` (case-insensitive); dubs use `"… - dubbed-auto"` |
| `languages_match` (private) | `(left, right) -> bool` | Trimmed, case-insensitive equality |
| `is_original_audio` | `(&FormatInfo, video_language: Option<&str>) -> bool` | True when the track is flagged default, the note says `original`, or the track language equals the video language |

This predicate is shared by the paired HLS picker and `audio_tracks`, so the
fake and live extractor paths agree.

## `audio_tracks.rs`

| Item | Signature | Purpose |
| --- | --- | --- |
| `MAX_LABEL_CHARS` (private) | `64` | Label cap, same as captions |
| `is_dubbed_auto` | `(&FormatInfo) -> bool` | Note contains `dubbed-auto` |
| `is_pairable_audio` | `(&FormatInfo) -> bool` | HLS URL (ext `m3u8` or URL contains `.m3u8`), no `"`/CR/LF in the URL, no usable video codec, and audio codec absent or `mp4a*` |
| `audio_label` (private) | `(&FormatInfo) -> String` | Note prefix before `" - "`, else the note, else the language, else `Audio`, 64 chars |
| `dedupe_key` (private) | `(&FormatInfo) -> String` | Lowercased language, else the format id |
| `ordered_pairable_audio` | `<'a>(formats: &'a [FormatInfo], video_language: Option<&str>) -> Vec<&'a FormatInfo>` | One pick per key in yt-dlp order. A duplicate replaces the pick when the new one is original or the existing is not (same-signal duplicates keep the later, higher-quality itag). The default index is the first original, else 0. Then `order_tracks` applies default-first/embedded-next/dubbed-last |
| `build_audio_tracks` | `(formats, video_language) -> Vec<AudioTrack>` | Maps the ordered picks: `id = format_id`, label, trimmed non-empty language, `is_default = index == 0`, `auto_dubbed`, `src: None` |

No side effects, no errors. No count cap. Choice is per-viewer; room playback
state never changes on an audio switch.

## `captions.rs`

Owns the `textTracks[]` wire shape. `src` stays the raw upstream URL with
`needs_mint = true`; the mint layer proxies it.

| Item | Signature | Purpose |
| --- | --- | --- |
| `MAX_LABEL_CHARS` (private) | `64` | |
| `is_fetchable_http` (private) | `(url) -> bool` | Parses and requires `http`/`https` |
| `short_label` (private) | `(raw, fallback) -> String` | Trim, fallback when empty, 64 chars |
| `is_original_language` (private) | `(track_lang, original) -> bool` | Exact match or base-subtag match (`en` ≈ `en-US`), case-insensitive, split on `-`/`_` |
| `build_text_tracks` | `(subtitles: &[Subtitle], original_language: Option<&str>) -> Vec<TextTrack>` | See rules below |

`build_text_tracks` rules:

* Two passes, manual subtitles (`is_automatic == false`) first so they win
  ties, then automatic captions.
* Candidates without a language code or with a non-HTTP(S) URL are skipped.
* One pick per language code. A VTT candidate replaces an already-picked
  non-VTT one.
* Default index: the original-language pick if present, else 0.
* `order_tracks` sorts: default first, other embedded tracks, automatic
  captions last; each bucket in language order.
* Output: `id = "{language}-{index+1}"` (`track` when no language), `src` raw,
  label from `language_name` else the language else `track`, `kind =
  Captions|Subtitles` by `is_automatic`, `track_type = extension.as_str()`
  (`vtt`, `srt`, …), `is_default = index == 0`, `needs_mint = true`.
* No count cap.

## `track_order.rs`

```rust
pub fn order_tracks<T>(items: Vec<T>, default_index: usize,
    is_auto: impl Fn(&T) -> bool, lang: impl Fn(&T) -> String) -> Vec<T>
```

Empty input returns empty. The default index is clamped to the last element,
removed, and placed first. The rest split into embedded and automatic
(`is_auto`), each stably sorted by `lang`, embedded first. The default stays
first even when it is itself auto-generated. Clients must not re-sort.
No side effects, no errors.

## `chapters.rs`

| Item | Signature | Purpose |
| --- | --- | --- |
| `build_chapters` | `(raw: &[Chapter], duration_secs: Option<u64>) -> Vec<PlaylistChapter>` | Convert extractor chapters to millisecond spans (see below); returns empty when fewer than two survive |
| `span` (private) | `(&Chapter, limit_ms: Option<u64>) -> Option<PlaylistChapter>` | Malformed (non-finite/negative/empty) spans dropped; a start at or past the limit is dropped; the end is clamped to the limit; `end <= start` dropped |
| `seconds_to_ms` (private) | `(f64) -> Option<u64>` | `Duration::try_from_secs_f64`, then whole ms; `None` for negative/non-finite/out-of-range |

`build_chapters` sorts by start, then clamps each end to the next start, then
drops zero-length spans (`end_ms > start_ms` retained). A list with fewer than
two chapters is no chapter list, so the seekbar stays unchanged.

No side effects, no errors.

//! Caption track list.
//!
//! Builds the playlist-item `textTracks[]` list from yt-dlp subtitle
//! metadata, and owns the [`TextTrack`] wire shape
//! (`id`/`src`/`label`/`language`/`kind`/`type`/`isDefault`): `type`
//! carries the bare container format (`vtt`, `srt`).
//!
//! Rules:
//!
//! * one track per language; manual subtitles win over automatic captions,
//!   and a VTT candidate replaces an already-picked non-VTT one;
//! * non-HTTP(S) or empty track URLs are skipped (unfetchable);
//! * tracks without a language code are skipped (no dedupe key, no id,
//!   no default selection);
//! * the original-language track (video `language`) takes `isDefault`
//!   (else the first track is the default); order is default first, other
//!   embedded tracks next, automatic captions last (each bucket in language
//!   order for determinism);
//! * no count cap (every usable track is kept); `src` stays the raw upstream URL with
//!   `needs_mint` set — media proxy mints the proxy token, mirroring the relay
//!   pattern of raw URLs + deferred minting — except YouTube timedtext URLs
//!   (no CORS headers; browsers refuse them), which the mint layer proxies
//!   same-origin (see [`is_youtube_timedtext_url`]).

use super::track_order::order_tracks;
use yt_dlp::model::caption::{Extension, Subtitle};

pub use crate::model::is_youtube_timedtext_url;
use bakawatch_schema::room::{TextTrack, TrackKind};

/// Label length cap: 64 chars.
const MAX_LABEL_CHARS: usize = 64;

fn is_fetchable_http(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
}

fn short_label(raw: &str, fallback: &str) -> String {
    let label = raw.trim();
    let label = if label.is_empty() { fallback } else { label };
    label.chars().take(MAX_LABEL_CHARS).collect()
}

/// True when `track_lang` names the video's original language: exact match
/// or base-subtag match (`en` ≈ `en-US`), case-insensitive.
fn is_original_language(track_lang: &str, original: &str) -> bool {
    let base = |tag: &str| {
        tag.trim()
            .split(['-', '_'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    let track = track_lang.trim();
    track.eq_ignore_ascii_case(original.trim()) || base(track) == base(original)
}

/// Build the full track list from flattened extractor subtitles
/// (manual first, then automatic — see `VideoInfo::subtitles`).
/// `original_language` is the video's own `language`, if reported.
pub fn build_text_tracks(
    subtitles: &[Subtitle],
    original_language: Option<&str>,
) -> Vec<TextTrack> {
    // One pick per language, keyed by code. Manual subtitles are visited
    // first so they win ties; a VTT candidate upgrades a non-VTT pick.
    let mut by_language: Vec<(String, usize)> = Vec::new();
    let mut picks: Vec<Subtitle> = Vec::new();
    for pass in [false, true] {
        for candidate in subtitles.iter().filter(|s| s.is_automatic == pass) {
            let Some(code) = candidate
                .language_code
                .as_deref()
                .map(str::trim)
                .filter(|c| !c.is_empty())
            else {
                continue;
            };
            if !is_fetchable_http(&candidate.url) {
                continue;
            }
            if let Some((_, index)) = by_language.iter().find(|(lang, _)| lang == code) {
                let existing = &picks[*index];
                if candidate.extension == Extension::Vtt && existing.extension != Extension::Vtt {
                    picks[*index] = candidate.clone();
                }
            } else {
                by_language.push((code.to_owned(), picks.len()));
                picks.push(candidate.clone());
            }
        }
    }

    // Default first, other embedded tracks next, automatic captions last
    // (each bucket in language order); the default survives even when it
    // is itself automatic.
    let default_index = original_language
        .and_then(|original| {
            picks.iter().position(|s| {
                is_original_language(s.language_code.as_deref().unwrap_or_default(), original)
            })
        })
        .unwrap_or(0);
    let picks = order_tracks(
        picks,
        default_index,
        |s: &Subtitle| s.is_automatic,
        |s: &Subtitle| s.language_code.as_deref().unwrap_or_default().to_owned(),
    );
    picks
        .into_iter()
        .enumerate()
        .map(|(index, track)| {
            let language = track
                .language_code
                .clone()
                .map(|c| c.trim().to_owned())
                .filter(|c| !c.is_empty());
            let label = short_label(
                track.language_name.as_deref().unwrap_or_default(),
                language.as_deref().unwrap_or("track"),
            );
            TextTrack {
                id: format!("{}-{}", language.as_deref().unwrap_or("track"), index + 1),
                src: track.url.clone(),
                label,
                language,
                kind: if track.is_automatic {
                    TrackKind::Captions
                } else {
                    TrackKind::Subtitles
                },
                track_type: track.extension.as_str().to_owned(),
                is_default: index == 0,
                fonts: Vec::new(),
                needs_mint: true,
            }
        })
        .collect()
}

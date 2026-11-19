//! Caption track list (N03, PLAN §2.5).
//!
//! Builds the playlist-item `textTracks[]` list from yt-dlp subtitle
//! metadata, and owns the [`TextTrack`] wire shape. The shape matches the
//! old `playlistTextTrackSchema` (`id`/`src`/`label`/`language`/`kind`/
//! `type`/`isDefault`), except `type` carries the bare container format
//! (`vtt`, `srt`) instead of the old `text/vtt` MIME.
//!
//! Rules (ported from the old `parse-dump.ts` + `caption-tracks.ts`):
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
//!   `needs_mint` set — T20 mints the proxy token, mirroring the T19 relay
//!   pattern of raw URLs + deferred minting — except YouTube timedtext URLs
//!   (no CORS headers; browsers refuse them), which the mint layer proxies
//!   same-origin (see [`is_youtube_timedtext_url`]).

use super::track_order::order_tracks;
use serde::Serialize;
use yt_dlp::model::caption::{Extension, Subtitle};

/// Label length cap, matching the old title sanitizer's 64-char slice.
const MAX_LABEL_CHARS: usize = 64;

/// Track kind: manual upload vs machine-generated caption.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackKind {
    /// Automatically generated caption.
    Captions,
    /// Human-uploaded subtitle.
    Subtitles,
}

/// One playlist text track. `serde` is camelCase for later wire use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextTrack {
    /// Track id (`{language}-{position}`, 1-based).
    pub id: String,
    /// Source URL: raw upstream URL until T20 mints the proxy token.
    pub src: String,
    /// Display label (track name or language, ≤64 chars).
    pub label: String,
    /// BCP-47 language tag, when known.
    pub language: Option<String>,
    /// Manual subtitle vs automatic caption.
    pub kind: TrackKind,
    /// Container format (`vtt`, `srt`, …). Wire name `type`.
    #[serde(rename = "type")]
    pub track_type: String,
    /// True for the original-language track (else the first track).
    pub is_default: bool,
    /// True while `src` is unminted. Skipped on the wire so the old
    /// schema still validates.
    #[serde(skip_serializing)]
    pub needs_mint: bool,
}

fn is_fetchable_http(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
}

/// True when `src` is a YouTube timedtext caption URL.
///
/// Timedtext serves no `Access-Control-Allow-Origin`, so browsers refuse
/// the raw upstream URL (CORS). The mint layer routes these through the
/// same-origin media proxy instead of leaving them raw on the wire. The
/// host match is exact (`youtube.com` or `*.youtube.com`) so lookalikes
/// like `notyoutube.com` or `youtube.com.evil.com` never match.
#[must_use]
pub fn is_youtube_timedtext_url(src: &str) -> bool {
    let Ok(url) = url::Url::parse(src) else {
        return false;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    if host != "youtube.com" && !host.ends_with(".youtube.com") {
        return false;
    }
    url.path().starts_with("/api/timedtext")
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
            match by_language.iter().find(|(lang, _)| lang == code) {
                Some((_, index)) => {
                    let existing = &picks[*index];
                    if candidate.extension == Extension::Vtt && existing.extension != Extension::Vtt
                    {
                        picks[*index] = candidate.clone();
                    }
                }
                None => {
                    by_language.push((code.to_owned(), picks.len()));
                    picks.push(candidate.clone());
                }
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
                needs_mint: true,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manual(lang: &str, ext: Extension) -> Subtitle {
        Subtitle {
            language_code: Some(lang.to_owned()),
            language_name: Some(format!("{lang}-name")),
            url: format!("https://timedtext.example/{lang}.{}", ext.as_str()),
            extension: ext,
            is_automatic: false,
        }
    }

    fn automatic(lang: &str, ext: Extension) -> Subtitle {
        Subtitle {
            language_code: Some(lang.to_owned()),
            language_name: None,
            url: format!("https://timedtext.example/auto-{lang}.{}", ext.as_str()),
            extension: ext,
            is_automatic: true,
        }
    }

    #[test]
    fn keeps_every_track_without_a_cap() {
        let many: Vec<Subtitle> = (0..60)
            .map(|i| manual(&format!("lang{i:02}"), Extension::Vtt))
            .collect();
        let tracks = build_text_tracks(&many, None);
        assert_eq!(tracks.len(), 60);
    }

    #[test]
    fn default_goes_to_original_language_first() {
        let tracks = build_text_tracks(
            &[manual("es", Extension::Vtt), manual("en", Extension::Vtt)],
            Some("en"),
        );
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].language.as_deref(), Some("en"));
        assert!(tracks[0].is_default);
        assert!(!tracks[1].is_default);
    }

    #[test]
    fn automatic_captions_sort_after_embedded() {
        let tracks = build_text_tracks(
            &[
                automatic("ar", Extension::Vtt),
                manual("es", Extension::Vtt),
                manual("en", Extension::Vtt),
                automatic("de", Extension::Vtt),
            ],
            Some("en"),
        );
        let langs: Vec<_> = tracks
            .iter()
            .map(|t| t.language.as_deref().unwrap_or_default())
            .collect();
        assert_eq!(langs, vec!["en", "es", "ar", "de"]);
        assert!(tracks[0].is_default);
        assert_eq!(tracks.iter().filter(|t| t.is_default).count(), 1);
        assert_eq!(tracks[2].kind, TrackKind::Captions);
        assert_eq!(tracks[3].kind, TrackKind::Captions);
    }

    #[test]
    fn default_falls_back_to_first_without_original() {
        let tracks = build_text_tracks(&[manual("es", Extension::Vtt)], None);
        assert!(tracks[0].is_default);
    }

    #[test]
    fn regional_variant_matches_original_language() {
        let tracks = build_text_tracks(&[manual("en-US", Extension::Vtt)], Some("en"));
        assert!(tracks[0].is_default);
    }

    #[test]
    fn vtt_upgrades_non_vtt_pick_and_manual_wins_ties() {
        // Ported rule (old parse-dump.ts): first pick per language wins,
        // except a VTT candidate replaces a non-VTT pick — even an
        // automatic VTT over a manual SRT (players handle VTT natively).
        // Same-format ties keep the manual track (visited first).
        let tracks = build_text_tracks(
            &[
                automatic("en", Extension::Vtt),
                manual("en", Extension::Srt),
                manual("fr", Extension::Srt),
                manual("fr", Extension::Vtt),
                automatic("de", Extension::Srt),
                manual("de", Extension::Srt),
            ],
            None,
        );
        assert_eq!(tracks.len(), 3);
        let en = tracks
            .iter()
            .find(|t| t.language.as_deref() == Some("en"))
            .expect("en track");
        assert_eq!(en.kind, TrackKind::Captions);
        assert_eq!(en.track_type, "vtt");
        let fr = tracks
            .iter()
            .find(|t| t.language.as_deref() == Some("fr"))
            .expect("fr track");
        assert_eq!(fr.kind, TrackKind::Subtitles);
        assert_eq!(fr.track_type, "vtt");
        let de = tracks
            .iter()
            .find(|t| t.language.as_deref() == Some("de"))
            .expect("de track");
        assert_eq!(de.kind, TrackKind::Subtitles);
        assert_eq!(de.track_type, "srt");
    }

    #[test]
    fn kinds_and_unminted_src_are_marked() {
        let tracks = build_text_tracks(
            &[
                manual("en", Extension::Vtt),
                automatic("es", Extension::Srt),
            ],
            Some("en"),
        );
        let en = &tracks[0];
        assert_eq!(en.kind, TrackKind::Subtitles);
        assert_eq!(en.track_type, "vtt");
        assert!(en.needs_mint);
        let es = tracks
            .iter()
            .find(|t| t.language.as_deref() == Some("es"))
            .expect("es track");
        assert_eq!(es.kind, TrackKind::Captions);
        assert!(es.needs_mint);
    }

    #[test]
    fn youtube_timedtext_detection() {
        assert!(is_youtube_timedtext_url(
            "https://www.youtube.com/api/timedtext?v=abc&lang=en&fmt=vtt"
        ));
        assert!(is_youtube_timedtext_url(
            "https://youtube.com/api/timedtext?v=abc&lang=en&fmt=vtt"
        ));
        assert!(is_youtube_timedtext_url(
            "https://m.youtube.com/api/timedtext?v=abc&lang=en&fmt=vtt"
        ));
        // Same host but not a caption endpoint: untouched.
        assert!(!is_youtube_timedtext_url(
            "https://www.youtube.com/watch?v=abc"
        ));
        // Non-YouTube caption hosts: untouched.
        assert!(!is_youtube_timedtext_url("https://cdn.example/en.vtt"));
        // Host lookalikes must never match.
        assert!(!is_youtube_timedtext_url(
            "https://notyoutube.com/api/timedtext?lang=en"
        ));
        assert!(!is_youtube_timedtext_url(
            "https://youtube.com.evil.example/api/timedtext?lang=en"
        ));
        // Unfetchable or unparsable input: no match.
        assert!(!is_youtube_timedtext_url(
            "ftp://www.youtube.com/api/timedtext?lang=en"
        ));
        assert!(!is_youtube_timedtext_url("not a url"));
    }

    #[test]
    fn skips_unusable_tracks() {
        let mut bad = manual("en", Extension::Vtt);
        bad.url = "ftp://cdn.example/en.vtt".to_owned();
        let mut no_lang = manual("fr", Extension::Vtt);
        no_lang.language_code = None;
        let tracks = build_text_tracks(&[bad, no_lang], None);
        assert!(tracks.is_empty());
    }

    #[test]
    fn wire_shape_matches_old_schema_keys() {
        let tracks = build_text_tracks(&[manual("en", Extension::Vtt)], Some("en"));
        let value = serde_json::to_value(&tracks).expect("serializes");
        let track = &value[0];
        assert_eq!(track["id"], "en-1");
        assert_eq!(track["kind"], "subtitles");
        assert_eq!(track["type"], "vtt");
        assert_eq!(track["isDefault"], true);
        assert!(track.get("needs_mint").is_none());
        assert!(track.get("needsMint").is_none());
    }
}

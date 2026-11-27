//! Audio and subtitle tracks of a Jellyfin item.
//!
//! The lists come from the chosen media source's `MediaStreams`:
//!
//! * audio streams become `audioTracks`, one per stream index. Each track
//!   names its own transcoded master with `AudioStreamIndex`, so a switch
//!   swaps the source. (Option (a), one `EXT-X-MEDIA` rendition per track in
//!   a synthetic master, needs audio-only renditions Jellyfin was not
//!   verified to serve for video items; option (b) reuses the verified
//!   master shape, see the card's spike note.)
//! * text subtitles (srt, subrip, ass, ssa, vtt, webvtt) become `textTracks`
//!   as Jellyfin's WebVTT conversion. ASS styling is lost in that conversion.
//!   External subtitle files are streams too and take the same path.
//! * image subtitles (PGS, VobSub, DVB, …) are not burned in. Their labels
//!   are returned as unavailable.
//!
//! Every track URL carries the server key, so the mint step replaces each
//! one with a proxy URL before it is stored.

use serde::Deserialize;

use super::language::bcp47;
use crate::config::JellyfinServer;
use crate::model::ResolveFailure;
use bakawatch_schema::room::{AudioTrack, TextTrack, TrackKind};

/// Label cap, matching the other track lists (64 chars).
const MAX_LABEL_CHARS: usize = 64;

/// Subtitle codecs Jellyfin serves as WebVTT.
const TEXT_CODECS: &[&str] = &["srt", "subrip", "ass", "ssa", "vtt", "webvtt"];

/// One `MediaSources[].MediaStreams` entry (only the fields the lists use).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct MediaStreamDto {
    #[serde(rename = "Type", default)]
    kind: String,
    #[serde(default)]
    index: Option<i64>,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    display_title: Option<String>,
    #[serde(default)]
    codec: Option<String>,
    #[serde(default)]
    is_default: bool,
}

/// The audio and subtitle lists of one media source.
#[derive(Debug, Default, PartialEq)]
pub struct SourceTracks {
    /// Audio renditions, the flagged default first.
    pub audio: Vec<AudioTrack>,
    /// Text subtitles, in Jellyfin order with flagged defaults first.
    pub text: Vec<TextTrack>,
    /// Labels of subtitles that cannot be served as text.
    pub unavailable: Vec<String>,
}

/// Streams of one Jellyfin `Type` that have an index.
fn of_kind<'a>(streams: &'a [MediaStreamDto], kind: &str) -> Vec<&'a MediaStreamDto> {
    streams
        .iter()
        .filter(|stream| stream.kind.eq_ignore_ascii_case(kind) && stream.index.is_some())
        .collect()
}

/// The flagged default moves to the front; the rest keep Jellyfin order.
/// Without a flag the first stream is the default.
fn default_first(mut streams: Vec<&MediaStreamDto>) -> Vec<&MediaStreamDto> {
    if streams.is_empty() {
        return streams;
    }
    let position = streams
        .iter()
        .position(|stream| stream.is_default)
        .unwrap_or(0);
    let default = streams.remove(position);
    streams.insert(0, default);
    streams
}

fn is_text_codec(codec: Option<&str>) -> bool {
    codec.is_some_and(|codec| {
        TEXT_CODECS
            .iter()
            .any(|known| codec.eq_ignore_ascii_case(known))
    })
}

impl MediaStreamDto {
    fn language(&self) -> Option<String> {
        self.language.as_deref().and_then(bcp47)
    }
}

impl MediaStreamDto {
    /// Title, else display title, else language, else the fallback. Capped.
    fn label(&self, fallback: &str) -> String {
        [
            self.title.as_deref(),
            self.display_title.as_deref(),
            self.language.as_deref(),
        ]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|text| !text.is_empty())
        .unwrap_or(fallback)
        .chars()
        .take(MAX_LABEL_CHARS)
        .collect()
    }
}

impl JellyfinServer {
    /// Audio and subtitle tracks for `source_id` of `item_id`.
    ///
    /// # Errors
    ///
    /// Only when a track URL cannot be built from the server base URL.
    pub fn source_tracks(
        &self,
        item_id: &str,
        source_id: &str,
        streams: &[MediaStreamDto],
    ) -> Result<SourceTracks, ResolveFailure> {
        let audio = self.audio_tracks(item_id, source_id, streams)?;
        let (text, unavailable) = self.text_tracks(item_id, source_id, streams)?;
        Ok(SourceTracks {
            audio,
            text,
            unavailable,
        })
    }
}

impl JellyfinServer {
    fn audio_tracks(
        &self,
        item_id: &str,
        source_id: &str,
        streams: &[MediaStreamDto],
    ) -> Result<Vec<AudioTrack>, ResolveFailure> {
        let mut out = Vec::new();
        for (position, stream) in default_first(of_kind(streams, "Audio"))
            .into_iter()
            .enumerate()
        {
            let Some(index) = stream.index else {
                continue;
            };
            let src = self.video_master_url(item_id, source_id, Some(index))?;
            out.push(AudioTrack {
                id: index.to_string(),
                label: stream.label("Audio"),
                language: stream.language(),
                is_default: position == 0,
                auto_dubbed: false,
                src: Some(src.to_string()),
            });
        }
        Ok(out)
    }
}

impl JellyfinServer {
    fn text_tracks(
        &self,
        item_id: &str,
        source_id: &str,
        streams: &[MediaStreamDto],
    ) -> Result<(Vec<TextTrack>, Vec<String>), ResolveFailure> {
        let (text, image): (Vec<&MediaStreamDto>, Vec<&MediaStreamDto>) =
            of_kind(streams, "Subtitle")
                .into_iter()
                .partition(|stream| is_text_codec(stream.codec.as_deref()));
        let unavailable = image
            .into_iter()
            .map(|stream| stream.label("Subtitles"))
            .collect();
        let mut out = Vec::new();
        for (position, stream) in default_first(text).into_iter().enumerate() {
            let Some(index) = stream.index else {
                continue;
            };
            let language = stream.language();
            let src = self.keyed_url(
                &format!("Videos/{item_id}/{source_id}/Subtitles/{index}/Stream.vtt"),
                &[],
            )?;
            out.push(TextTrack {
                id: format!(
                    "{}-{}",
                    language.as_deref().unwrap_or("track"),
                    position + 1
                ),
                src: src.to_string(),
                label: stream.label("Subtitles"),
                language,
                kind: TrackKind::Subtitles,
                track_type: "vtt".to_owned(),
                // Only a stream Jellyfin flags as default is selected by default;
                // an unflagged subtitle never turns on by itself.
                is_default: stream.is_default,
                needs_mint: true,
            });
        }
        Ok((out, unavailable))
    }
}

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
//! * text subtitles (srt, subrip, ass, ssa, vtt, webvtt) become `textTracks`.
//!   Every format but ASS/SSA is served as Jellyfin's WebVTT conversion. ASS
//!   and SSA are served raw (`Stream.ass` / `Stream.ssa`) so the player can
//!   render their styling; their track `type` is the format. External
//!   subtitle files are streams too and take the same path.
//! * image subtitles (PGS, VobSub, DVB, ...) are not burned in. Their labels
//!   are returned as unavailable.
//!
//! Every track URL carries the server key, so the mint step replaces each
//! one with a proxy URL before it is stored.

use serde::Deserialize;

use super::language::bcp47;
use super::renditions::SOURCE;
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
    height: Option<i64>,
    #[serde(default)]
    is_default: bool,
    #[serde(default)]
    is_external: bool,
}

/// One `MediaSources[].MediaAttachments` entry: the embedded files of a source
/// (fonts for styled subtitles, among others).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct MediaAttachmentDto {
    #[serde(default)]
    index: Option<i64>,
    #[serde(default)]
    file_name: Option<String>,
    #[serde(default)]
    mime_type: Option<String>,
}

/// Font extensions libass loads; other attachments are not fonts for it.
const FONT_EXTENSIONS: &[&str] = &[".ttf", ".otf", ".woff", ".woff2"];

impl MediaAttachmentDto {
    /// A font: a font MIME type, or a font file name with a loadable extension.
    #[must_use]
    pub fn is_font(&self) -> bool {
        let mime = self.mime_type.as_deref().unwrap_or_default().to_lowercase();
        let name = self.file_name().unwrap_or_default().to_lowercase();
        mime.contains("font") || FONT_EXTENSIONS.iter().any(|ext| name.ends_with(ext))
    }

    /// Attachment index (the path segment Jellyfin serves it under).
    #[must_use]
    pub fn index(&self) -> Option<i64> {
        self.index
    }

    /// The attachment's file name, when Jellyfin reports one.
    #[must_use]
    pub fn file_name(&self) -> Option<&str> {
        self.file_name.as_deref()
    }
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

/// The audio stream the player starts on: the first audio track it lists
/// (flagged default, else the first stream). `None` without an audio stream.
#[must_use]
pub fn default_audio_index(streams: &[MediaStreamDto]) -> Option<i64> {
    default_first(of_kind(streams, "Audio"))
        .first()
        .and_then(|stream| stream.index)
}

/// The source's frame height: the first video stream's `Height`, when reported.
#[must_use]
pub fn video_height(streams: &[MediaStreamDto]) -> Option<u32> {
    streams
        .iter()
        .find(|stream| stream.kind.eq_ignore_ascii_case("Video"))
        .and_then(|stream| stream.height)
        .and_then(|height| u32::try_from(height).ok())
        .filter(|height| *height > 0)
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

/// The Index of every external subtitle file. Jellyfin lists these before the
/// embedded streams, so they are the ones that shift the embedded Indexes.
fn external_indices(subtitles: &[&MediaStreamDto]) -> Vec<i64> {
    subtitles
        .iter()
        .filter(|stream| stream.is_external)
        .filter_map(|stream| stream.index)
        .collect()
}

/// The index the subtitle route serves a stream under. Jellyfin's Index counts the
/// external subtitle files listed before the stream, but the route serves the file at
/// the container position, one less per external file (Swiftfin#2437 describes the same
/// shift for mpv): so the route index of an embedded stream is the Index minus the
/// external files before it. An external file is served under its own Index.
fn route_index(index: i64, is_external: bool, external: &[i64]) -> i64 {
    if is_external {
        return index;
    }
    let before = external.iter().filter(|&&lower| lower < index).count();
    index - i64::try_from(before).unwrap_or(0)
}

fn is_text_codec(codec: Option<&str>) -> bool {
    codec.is_some_and(|codec| {
        TEXT_CODECS
            .iter()
            .any(|known| codec.eq_ignore_ascii_case(known))
    })
}

/// The format a text subtitle is served in: the styled ASS/SSA codecs stay
/// raw, every other text codec is Jellyfin's WebVTT conversion.
fn served_format(codec: Option<&str>) -> &'static str {
    match codec {
        Some(codec) if codec.eq_ignore_ascii_case("ass") => "ass",
        Some(codec) if codec.eq_ignore_ascii_case("ssa") => "ssa",
        _ => "vtt",
    }
}

/// The subtitle's own format, as the menu labels it: `srt`, `vtt`, `ass`, `ssa`.
/// Jellyfin serves SRT as WebVTT, so this is the source format, not the served one.
fn source_format(codec: Option<&str>) -> &'static str {
    match codec {
        Some(codec) if codec.eq_ignore_ascii_case("ass") => "ass",
        Some(codec) if codec.eq_ignore_ascii_case("ssa") => "ssa",
        Some(codec)
            if codec.eq_ignore_ascii_case("vtt") || codec.eq_ignore_ascii_case("webvtt") =>
        {
            "vtt"
        }
        _ => "srt",
    }
}

impl MediaStreamDto {
    fn language(&self) -> Option<String> {
        self.language.as_deref().and_then(bcp47)
    }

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
            let src = self.video_master_url(item_id, source_id, Some(index), SOURCE)?;
            // The quality ladder of this track: each quality master carries
            // this track's audio, so a pinned quality keeps the pick.
            let streams = super::renditions::video_streams(
                self,
                item_id,
                source_id,
                Some(index),
                video_height(streams),
            )?;
            out.push(AudioTrack {
                id: index.to_string(),
                label: stream.label("Audio"),
                language: stream.language(),
                is_default: position == 0,
                auto_dubbed: false,
                src: Some(src.to_string()),
                streams,
            });
        }
        Ok(out)
    }

    fn text_tracks(
        &self,
        item_id: &str,
        source_id: &str,
        streams: &[MediaStreamDto],
    ) -> Result<(Vec<TextTrack>, Vec<String>), ResolveFailure> {
        let subtitles = of_kind(streams, "Subtitle");
        let external = external_indices(&subtitles);
        let (text, image): (Vec<&MediaStreamDto>, Vec<&MediaStreamDto>) = subtitles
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
            let format = served_format(stream.codec.as_deref());
            let route = route_index(index, stream.is_external, &external);
            let src = self.keyed_url(
                &format!("Videos/{item_id}/{source_id}/Subtitles/{route}/Stream.{format}"),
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
                track_type: source_format(stream.codec.as_deref()).to_owned(),
                // Only a stream Jellyfin flags as default is selected by default;
                // an unflagged subtitle never turns on by itself.
                is_default: stream.is_default,
                // Set by the font step (styled tracks only).
                fonts: Vec::new(),
                needs_mint: true,
            });
        }
        unique_labels(&mut out);
        Ok((out, unavailable))
    }
}

/// The player picks a track by its label, so two tracks must never share one:
/// the second and later duplicates get ` #n` (the first keeps its name).
fn unique_labels(tracks: &mut [TextTrack]) {
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for track in tracks {
        let count = seen.entry(track.label.clone()).or_insert(0);
        *count += 1;
        if *count > 1 {
            track.label = format!("{} #{count}", track.label);
        }
    }
}

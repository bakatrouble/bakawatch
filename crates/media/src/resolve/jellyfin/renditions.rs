//! Qualities of a Jellyfin video item.
//!
//! The source quality is the item's transcoded master, as before. Each lower
//! step of the ladder is the same master with `MaxHeight` and a lower
//! `VideoBitRate`, with its own `PlaySessionId` (see `video_master_url`), so a
//! switch starts its own transcode. Every URL carries the server key, so the
//! mint step replaces each stream with a proxy URL before it is stored.

use bakawatch_schema::room::MediaStream;

use super::client::MAX_STREAMING_BITRATE;
use crate::config::JellyfinServer;
use crate::model::ResolveFailure;

/// One quality of a video item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Rendition {
    /// Frame height the quality is listed as; `None` is the source ("Transcoded").
    pub height: Option<u32>,
    /// `MaxHeight` on the master request; `None` keeps the source resolution.
    pub max_height: Option<u32>,
    /// `VideoBitRate` on the master request (bits per second).
    pub bitrate: u64,
}

/// The item's own quality: no frame cap, the server's bitrate ceiling.
pub(super) const SOURCE: Rendition = Rendition {
    height: None,
    max_height: None,
    bitrate: MAX_STREAMING_BITRATE,
};

/// Lower qualities, highest first: (frame height, video bitrate).
const LADDER: [(u32, u64); 3] = [(720, 6_000_000), (480, 2_500_000), (360, 1_000_000)];

/// The qualities of an item whose source is `source_height` tall: the source,
/// then each ladder step below it. Without a known height only the source is
/// offered.
pub(super) fn ladder(source_height: Option<u32>) -> Vec<Rendition> {
    let lower = LADDER.iter().filter_map(|&(height, bitrate)| {
        source_height
            .filter(|source| height < *source)
            .map(|_| Rendition {
                height: Some(height),
                max_height: Some(height),
                bitrate,
            })
    });
    let source = Rendition {
        height: source_height,
        ..SOURCE
    };
    std::iter::once(source).chain(lower).collect()
}

/// The video streams of a video item, one per quality, the source first (id
/// `default`).
///
/// # Errors
///
/// A master URL that cannot be built from the configured base URL.
pub(super) fn video_streams(
    server: &JellyfinServer,
    item_id: &str,
    media_source_id: &str,
    audio_index: Option<i64>,
    source_height: Option<u32>,
) -> Result<Vec<MediaStream>, ResolveFailure> {
    ladder(source_height)
        .into_iter()
        .map(|rendition| -> Result<MediaStream, ResolveFailure> {
            let src = server
                .video_master_url(item_id, media_source_id, audio_index, rendition)?
                .to_string();
            Ok(MediaStream {
                id: stream_id(rendition),
                src,
                height: rendition.height,
                label: label(rendition),
                codecs: None,
                adaptive: true,
            })
        })
        .collect()
}

fn stream_id(rendition: Rendition) -> String {
    match rendition.max_height {
        Some(height) => format!("h{height}"),
        None => "default".to_owned(),
    }
}

fn label(rendition: Rendition) -> String {
    rendition
        .height
        .map_or_else(|| "Transcoded".to_owned(), |height| format!("{height}p"))
}

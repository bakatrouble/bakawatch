//! ABR publish + HLS variant playlists (L03, PLAN §2.2/§2.6).
//!
//! C2S `local-media:abr:publish {parentLocalMediaId, durationSec,
//! variants[1..8]}` stores the record on the parent meta (`media:local:{id}`
//! field `abr`; PLAN §4, no TTL). `GET .../hls` serves the master playlist
//! (single-variant fallback when ABR is not ready); `GET .../hls/{variantId}`
//! serves a VOD media playlist of byte ranges over the range route. Written
//! with `m3u8-rs` 6.0.1, never by hand.
//!
//! Segment approximation (no container index): `media-seek` (a `yt-dlp`
//! dependency) is only transitive, not in `[dependencies]`, so segments are
//! fixed 6 s slices mapped to bytes via `sizeBytes / durationSec`.
//! `RESOLUTION` width is a 16:9 estimate from height; `CODECS` only when
//! `mimeType` carries `codecs="..."` (RFC 6381).

use m3u8_rs::{ByteRange, MasterPlaylist, MediaPlaylist, MediaPlaylistType, VariantStream};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// C2S publish message / S2C stored reply.
pub const ABR_PUBLISH_MESSAGE_TYPE: &str = "local-media:abr:publish";
pub const ABR_READY_MESSAGE_TYPE: &str = "local-media:ready";
/// Variant count bounds per publish (PLAN §2.6: ≤8 ABR variants).
pub const MIN_VARIANTS: usize = 1;
pub const MAX_VARIANTS: usize = 8;
/// `label` ≤ 64 chars.
pub const MAX_LABEL_CHARS: usize = 64;
/// Numeric schema bounds: bandwidth (bit/s), sizeBytes, height (px).
pub const MAX_BANDWIDTH_BPS: u64 = 200_000_000;
pub const MAX_VARIANT_BYTES: u64 = 1 << 43;
pub const MAX_HEIGHT_PX: u32 = 4320;
/// `durationSec`: finite, positive, at most one week.
pub const MAX_DURATION_SECS: f64 = 7.0 * 24.0 * 3600.0;
/// Media time per HLS segment (VOD; byte math is the estimate above).
pub const SEGMENT_SECS: f64 = 6.0;
/// `Cache-Control` max-age for HLS playlists (variant set can re-publish).
pub const HLS_MAX_AGE_SECS: u64 = 5;
/// Content type of both HLS routes.
pub const HLS_CONTENT_TYPE: &str = "application/vnd.apple.mpegurl";

/// One ABR rendition, as published by the provider browser.
/// @openapi
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AbrVariant {
    /// Rendition file's own `media:local:{id}`.
    pub local_media_id: String,
    /// Height in px (width estimated 16:9, see module docs).
    pub height: u32,
    /// Bits per second (1..=[`MAX_BANDWIDTH_BPS`]).
    pub bandwidth: u64,
    /// Display label (≤64 chars).
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    /// Rendition size in bytes (1..=[`MAX_VARIANT_BYTES`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    /// Display name.
    #[serde(default)]
    pub name: String,
}

/// ABR record stored on the parent meta (`abr` field): `status` is always
/// `"ready"`; `duration_sec` drives the 6 s segmentation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AbrInfo {
    pub status: String,
    pub duration_sec: f64,
    pub variants: Vec<AbrVariant>,
}

/// Validated `local-media:abr:publish` payload.
#[derive(Clone, Debug, PartialEq)]
pub struct AbrPublish {
    pub parent_id: String,
    pub duration_sec: f64,
    pub variants: Vec<AbrVariant>,
}

/// Why a publish was rejected (surfaced as `invalid_payload`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbrPublishError(pub &'static str);

/// Decoded C2S `local-media:abr:publish` fields the WS transport hands
/// over. A media-owned view (the `variants` are the media-owned
/// [`AbrVariant`]; no WS schema import): the monolith adapts its
/// `AbrPublishMessage` into this before parsing.
#[derive(Clone, Copy, Debug)]
pub struct AbrPublishFields<'a> {
    /// Parent local media id the renditions belong to.
    pub parent_local_media_id: &'a str,
    /// Parent duration in seconds.
    pub duration_sec: f64,
    /// Rendition objects, 1–8 entries.
    pub variants: &'a [AbrVariant],
}

/// Validate a decoded C2S `local-media:abr:publish` message: the parent id
/// (trimmed, non-empty, ≤128 chars), a finite positive duration within
/// [`MAX_DURATION_SECS`], and 1–8 renditions with unique ids and heights.
pub fn parse_abr_publish(msg: AbrPublishFields<'_>) -> Result<AbrPublish, AbrPublishError> {
    let parent_id = msg.parent_local_media_id.trim();
    if parent_id.is_empty() || parent_id.len() > 128 {
        return Err(AbrPublishError("bad_parent"));
    }
    let duration_sec = msg.duration_sec;
    if !duration_sec.is_finite() || duration_sec <= 0.0 || duration_sec > MAX_DURATION_SECS {
        return Err(AbrPublishError("bad_duration"));
    }
    if msg.variants.len() < MIN_VARIANTS || msg.variants.len() > MAX_VARIANTS {
        return Err(AbrPublishError("bad_variant_count"));
    }
    let mut variants = Vec::with_capacity(msg.variants.len());
    let mut ids = std::collections::HashSet::new();
    let mut heights = std::collections::HashSet::new();
    for item in msg.variants {
        let variant = parse_variant(item)?;
        if !ids.insert(variant.local_media_id.clone()) {
            return Err(AbrPublishError("duplicate_variant_id"));
        }
        if !heights.insert(variant.height) {
            return Err(AbrPublishError("duplicate_height"));
        }
        variants.push(variant);
    }
    Ok(AbrPublish {
        parent_id: parent_id.to_owned(),
        duration_sec,
        variants,
    })
}

/// Validate one decoded rendition. Serde already enforced the JSON shapes;
/// the bounds below (id trim/length, height/bandwidth ranges, label/name
/// lengths, `sizeBytes` range) are the publish contract.
fn parse_variant(item: &AbrVariant) -> Result<AbrVariant, AbrPublishError> {
    let local_media_id = item.local_media_id.trim();
    if local_media_id.is_empty() || local_media_id.len() > 128 {
        return Err(AbrPublishError("bad_variant_id"));
    }
    if item.height < 1 || item.height > MAX_HEIGHT_PX {
        return Err(AbrPublishError("bad_height"));
    }
    if item.bandwidth < 1 || item.bandwidth > MAX_BANDWIDTH_BPS {
        return Err(AbrPublishError("bad_bandwidth"));
    }
    if item.label.chars().count() > MAX_LABEL_CHARS {
        return Err(AbrPublishError("bad_label"));
    }
    let size_ok = matches!(item.size_bytes, Some(s) if (1..=MAX_VARIANT_BYTES).contains(&s));
    if !size_ok && item.size_bytes.is_some() {
        return Err(AbrPublishError("bad_size"));
    }
    if item.name.len() > 256 {
        return Err(AbrPublishError("bad_name"));
    }
    let mut variant = item.clone();
    local_media_id.clone_into(&mut variant.local_media_id);
    // Normalize the MIME: trim it, drop empty or over-128-char values.
    variant.mime_type = variant
        .mime_type
        .take()
        .map(|m| m.trim().to_owned())
        .filter(|m| !m.is_empty() && m.len() <= 128);
    Ok(variant)
}

/// Store a validated publish on the parent meta (`abr`, status ready).
pub fn apply_abr_to_meta(meta: &mut super::LocalMediaMeta, publish: &AbrPublish) {
    meta.abr = Some(AbrInfo {
        status: "ready".to_owned(),
        duration_sec: publish.duration_sec,
        variants: publish.variants.clone(),
    });
}

/// `local-media:ready` S2C reply for a stored parent publish. Built directly
/// as JSON (same shape the WS schema serializes; pinned by unit tests) so
/// this crate does not depend on the WS transport.
#[must_use]
pub fn abr_ready_event(room_id: &str, parent_id: &str) -> Value {
    serde_json::json!({
        "type": "local-media:ready",
        "roomId": room_id,
        "localMediaId": parent_id,
        "ready": true,
    })
}

/// Minimal encoding for `vt`/`uid` in generated URIs.
fn encode_query_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            let _ = std::fmt::Write::write_fmt(&mut out, format_args!("%{byte:02X}"));
        }
    }
    out
}

/// Variant playlist URI, carrying the viewer capability.
#[must_use]
pub fn variant_uri(parent_id: &str, variant_id: &str, vt: &str, uid: &str) -> String {
    format!(
        "/api/media/local/{}/hls/{}?vt={}&uid={}",
        encode_query_value(parent_id),
        encode_query_value(variant_id),
        encode_query_value(vt),
        encode_query_value(uid),
    )
}

/// Range route URI (one segment's bytes), carrying the viewer capability.
#[must_use]
pub fn segment_uri(media_id: &str, vt: &str, uid: &str) -> String {
    format!(
        "/api/media/local/{}?vt={}&uid={}",
        encode_query_value(media_id),
        encode_query_value(vt),
        encode_query_value(uid),
    )
}

/// `CODECS` from a MIME type, only with an RFC 6381 `codecs="..."` parameter.
fn codecs_from_mime(mime_type: Option<&str>) -> Option<String> {
    let params = mime_type?.split_once(';')?.1;
    for param in params.split(';') {
        let (name, value) = param.split_once('=')?;
        if name.trim().eq_ignore_ascii_case("codecs") {
            let codecs = value.trim().trim_matches('"').trim();
            if !codecs.is_empty() {
                return Some(codecs.to_owned());
            }
        }
    }
    None
}

/// 16:9 display width estimate from height (provider reports height only;
/// rounded down to an even number).
fn estimated_width(height: u32) -> u64 {
    u64::from(height) * 16 / 9 / 2 * 2
}

/// Master variant entry (BANDWIDTH always; RESOLUTION/CODECS when known).
fn master_variant(
    parent_id: &str,
    variant_id: &str,
    height: Option<u32>,
    bandwidth: u64,
    codecs: Option<String>,
    vt: &str,
    uid: &str,
) -> VariantStream {
    VariantStream {
        uri: variant_uri(parent_id, variant_id, vt, uid),
        bandwidth,
        codecs,
        resolution: height.map(|h| m3u8_rs::Resolution {
            width: estimated_width(h),
            height: u64::from(h),
        }),
        ..VariantStream::default()
    }
}

/// Master playlist text (single-variant fallback wraps the parent file).
#[must_use]
pub fn master_playlist_text(
    parent_id: &str,
    parent_mime: Option<&str>,
    abr: Option<&AbrInfo>,
    vt: &str,
    uid: &str,
) -> String {
    let variants = match abr {
        Some(abr) => abr
            .variants
            .iter()
            .map(|v| {
                master_variant(
                    parent_id,
                    &v.local_media_id,
                    Some(v.height),
                    v.bandwidth,
                    codecs_from_mime(v.mime_type.as_deref()),
                    vt,
                    uid,
                )
            })
            .collect(),
        // No duration without ABR, so no bitrate estimate either.
        None => vec![master_variant(
            parent_id,
            parent_id,
            None,
            2_000_000,
            codecs_from_mime(parent_mime),
            vt,
            uid,
        )],
    };
    let playlist = MasterPlaylist {
        variants,
        ..MasterPlaylist::default()
    };
    let mut text = Vec::new();
    // `Vec<u8>` as the writer never fails, and `m3u8-rs` emits ASCII, so
    // neither step can fail: errors are ignored, non-UTF-8 is lossy-mapped
    // (unreachable for ASCII output), never panicked.
    let _ = playlist.write_to(&mut text);
    String::from_utf8_lossy(&text).into_owned()
}

/// One planned VOD segment: byte range (`offset`, `length`) + `duration`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentPlan {
    pub offset: u64,
    pub length: u64,
    pub duration: f64,
}

/// Split `size_bytes` into 6 s segments at the average bitrate, spread
/// evenly so the last byte is exactly covered.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)] // guarded finite positive duration; counts saturate, f64 exact for real media lengths.
pub fn plan_segments(size_bytes: u64, duration_sec: f64) -> Vec<SegmentPlan> {
    if size_bytes == 0 || !duration_sec.is_finite() || duration_sec <= 0.0 {
        return Vec::new();
    }
    let count = ((duration_sec / SEGMENT_SECS).ceil() as u64).max(1);
    (0..count)
        .map(|index| {
            let offset = index * size_bytes / count;
            let end = (index + 1) * size_bytes / count;
            let duration = if index + 1 == count {
                duration_sec - SEGMENT_SECS * (count - 1) as f64
            } else {
                SEGMENT_SECS
            };
            SegmentPlan {
                offset,
                length: end.saturating_sub(offset),
                duration: duration.max(0.1),
            }
        })
        .collect()
}

/// VOD media playlist: 6 s segments as byte ranges over the range route
/// (`media_id` is the variant file, or the parent file for the fallback).
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)] // 6 s segments: f32/f64 exact for real media lengths.
pub fn variant_playlist_text(
    media_id: &str,
    size_bytes: u64,
    duration_sec: f64,
    vt: &str,
    uid: &str,
) -> String {
    let uri = segment_uri(media_id, vt, uid);
    let segments = plan_segments(size_bytes, duration_sec)
        .into_iter()
        .map(|segment| m3u8_rs::MediaSegment {
            uri: uri.clone(),
            duration: segment.duration as f32,
            byte_range: Some(ByteRange {
                length: segment.length,
                offset: Some(segment.offset),
            }),
            ..m3u8_rs::MediaSegment::default()
        })
        .collect();
    let playlist = MediaPlaylist {
        version: Some(4),
        target_duration: SEGMENT_SECS.ceil() as u64,
        playlist_type: Some(MediaPlaylistType::Vod),
        segments,
        end_list: true,
        ..MediaPlaylist::default()
    };
    let mut text = Vec::new();
    // Same infallibility argument as the master playlist above.
    let _ = playlist.write_to(&mut text);
    String::from_utf8_lossy(&text).into_owned()
}

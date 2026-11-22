//! Shared inbound envelope for WS client messages (PLAN §2.3, flat).
//!
//! Moved from `bakasync::api::ws::schema` (SYNC-204 step 3): the flat
//! `{type, requestId, roomId, sourceUserId}` envelope plus the lenient
//! decoders shared by the C2S structs. Pure serde with no transport
//! dependency. The monolith re-exports from `api::ws::schema`.

/// Lenient optional string: anything that is not a string reads as absent.
#[allow(clippy::unnecessary_wraps)] // serde `deserialize_with` requires a `Result` return.
pub(crate) fn opt_string_lenient<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(
        <Option<String> as serde::Deserialize>::deserialize(deserializer)
            .ok()
            .flatten(),
    )
}

/// Lenient optional finite number: anything that is not a JSON number reads
/// as absent.
#[allow(clippy::unnecessary_wraps)] // serde `deserialize_with` requires a `Result` return.
pub(crate) fn opt_finite_lenient<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(<Option<f64> as serde::Deserialize>::deserialize(deserializer).unwrap_or(None))
}

/// Nullable optional string: absent reads as `None` (no change); an
/// explicit `null` reads as `Some(None)` (clear); a string reads as
/// `Some(Some(_))`.
#[allow(clippy::option_option)] // serde three-state field (absent/null/value); the standard Option<Option<T>> pattern.
pub(crate) fn opt_opt_string<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Some(<Option<String> as serde::Deserialize>::deserialize(
        deserializer,
    )?))
}

/// Lenient optional bool: anything that is not a bool reads as absent.
#[allow(clippy::unnecessary_wraps)] // serde `deserialize_with` requires a `Result` return.
pub(crate) fn opt_bool_lenient<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(<Option<bool> as serde::Deserialize>::deserialize(deserializer).unwrap_or(None))
}

/// Shared inbound envelope for every client message (PLAN §2.3, flat).
///
/// The wire stays flat: `{type, requestId?, roomId?, sourceUserId?, …fields
/// inline}`. Each C2S struct flattens this so the three meta fields are
/// declared once; [`ClientMessage`](c2s::ClientMessage) exposes them
/// per variant for dispatch (room lookup, rate-limit key, dedupe). `room_id`
/// stays lenient like the old field reads: a wrongly typed value reads as
/// absent and the socket's joined room applies.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
/// @openapi
pub struct Envelope {
    /// Client-supplied id used for `requestId` dedupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Room slug the message targets (SYNC-186: the wire keeps the slug);
    /// falls back to the socket's joined room when absent.
    #[serde(
        default,
        deserialize_with = "opt_string_lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub room_id: Option<String>,
    /// Sender identity, when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_user_id: Option<String>,
}

impl Envelope {
    /// Trimmed non-empty room slug, if any.
    #[must_use]
    pub fn room_slug(&self) -> Option<String> {
        self.room_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    }

    /// Trimmed non-empty sender identity, if any.
    #[must_use]
    pub fn source_user(&self) -> Option<String> {
        self.source_user_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    }
}

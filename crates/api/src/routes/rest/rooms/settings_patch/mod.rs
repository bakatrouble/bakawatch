//! Validated `PATCH /api/rooms/{id}/settings` patches: auth, value
//! checks, and in-memory application. Everything here runs before any
//! persistence, so a refusal changes nothing (all-or-nothing).

use axum::{http::StatusCode, response::Response};

use crate::routes::rest::http_problem::problem_response;
use crate::routes::rest::schema::room_settings::RoomSettingsPatch;
use bakasync_domain::room_display_name::set_display_name;
use bakasync_domain::room_security::{clear_join_password, set_default_role, set_youtube_iframe};
use bakasync_domain::state::{OwnerKind, Role, RoomState, now_ms};
use bakasync_ws::realtime::admission::Caller;
use bakasync_ws::realtime::argon::set_join_password_async;
use bakasync_ws::realtime::slugs::normalize_custom_slug;

/// Why `PATCH /api/rooms/{id}/settings` refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsError {
    /// Bad JSON shape or field value (empty password, `owner` default role,
    /// overlong display name, blank slug).
    InvalidPayload,
    /// A requested field needs a role the caller lacks (anonymous slug
    /// change included).
    Unauthorized,
    /// No session and no anonymous pair to identify the caller.
    Forbidden,
    /// Unknown room.
    RoomNotFound,
    /// The new slug is already claimed.
    SlugTaken,
    /// The new slug fails the custom-slug rules.
    SlugInvalid,
}

pub(crate) fn err(status: StatusCode, code: &str) -> Response {
    problem_response(status, code, None)
}

impl SettingsError {
    pub(crate) fn response(self) -> Response {
        match self {
            Self::InvalidPayload => err(StatusCode::BAD_REQUEST, "invalid_payload"),
            Self::Unauthorized => err(StatusCode::FORBIDDEN, "unauthorized"),
            Self::Forbidden => err(StatusCode::FORBIDDEN, "forbidden"),
            Self::RoomNotFound => err(StatusCode::NOT_FOUND, "room_not_found"),
            Self::SlugTaken => err(StatusCode::CONFLICT, "slug_taken"),
            Self::SlugInvalid => err(StatusCode::BAD_REQUEST, "slug_invalid"),
        }
    }
}

/// The validated patch: owned values, slug already normalized.
#[allow(clippy::option_option)] // serde three-state fields (absent/null/value); the standard Option<Option<T>> pattern.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ValidatedPatch {
    pub(crate) join_password: Option<Option<String>>,
    pub(crate) default_role: Option<Option<Role>>,
    pub(crate) youtube_iframe: Option<Option<bool>>,
    pub(crate) display_name: Option<Option<String>>,
    pub(crate) slug: Option<String>,
}

/// Check one resolved caller against every requested field, then validate
/// every value. `Ok` means the patch may apply with nothing persisted yet.
pub(crate) fn authorize_and_validate(
    saved: &RoomState,
    actor: &Caller,
    owner: bool,
    admin: bool,
    patch: RoomSettingsPatch,
) -> Result<ValidatedPatch, SettingsError> {
    let role = if owner {
        Role::Owner
    } else {
        saved
            .participants
            .get(actor.user_id())
            .map_or(Role::Guest, |entry| entry.role)
    };
    // Every requested field needs its WS role first, so a refusal changes
    // nothing no matter how many fields were sent.
    if patch.join_password.is_some() && role != Role::Owner {
        return Err(SettingsError::Unauthorized);
    }
    if patch.default_role.is_some() && role != Role::Owner {
        return Err(SettingsError::Unauthorized);
    }
    if patch.youtube_iframe.is_some() && role != Role::Owner && !admin {
        return Err(SettingsError::Unauthorized);
    }
    if patch.display_name.is_some() && !matches!(role, Role::Owner | Role::Moderator) {
        return Err(SettingsError::Unauthorized);
    }
    if patch.slug.is_some() {
        // Like the old `room:slug:set`: owner only, and only for signed-in
        // account owners — anonymous owners get `unauthorized`.
        if role != Role::Owner
            || !matches!(actor, Caller::Account { .. })
            || saved.owner_kind != OwnerKind::User
        {
            return Err(SettingsError::Unauthorized);
        }
    }
    // Then every value, still before any write.
    if patch
        .join_password
        .as_ref()
        .is_some_and(|password| password.as_deref().is_some_and(str::is_empty))
    {
        return Err(SettingsError::InvalidPayload);
    }
    // `defaultRole` is not tri-state: explicit null is `invalid_payload`,
    // unlike `joinPassword`/`youtubeIframe`/`displayName` where null clears.
    if patch.default_role == Some(None) {
        return Err(SettingsError::InvalidPayload);
    }
    if patch
        .default_role
        .is_some_and(|role| role == Some(Role::Owner))
    {
        return Err(SettingsError::InvalidPayload);
    }
    let slug = match patch.slug.as_deref() {
        None => None,
        Some(raw) => {
            if raw.trim().is_empty() {
                return Err(SettingsError::InvalidPayload);
            }
            match normalize_custom_slug(raw) {
                Ok(normalized) => Some(normalized),
                Err(_) => return Err(SettingsError::SlugInvalid),
            }
        }
    };
    Ok(ValidatedPatch {
        join_password: patch.join_password,
        default_role: patch.default_role,
        youtube_iframe: patch.youtube_iframe,
        display_name: patch.display_name,
        slug,
    })
}

/// Apply the validated patch to an in-memory copy: password hashing runs
/// off-thread like the old WS path. Pure validators run first
/// (`set_default_role` and `set_display_name` reject without mutating), so
/// a refusal leaves the copy — and the store — untouched.
pub(crate) async fn apply_patch(
    state: &mut RoomState,
    patch: &ValidatedPatch,
) -> Result<(), SettingsError> {
    let now = now_ms();
    match &patch.join_password {
        None => {}
        Some(None) => clear_join_password(state, now),
        Some(Some(password)) => set_join_password_async(state, password, now)
            .await
            .map_err(|_| SettingsError::InvalidPayload)?,
    }
    if let Some(Some(role)) = patch.default_role {
        set_default_role(state, role, now).map_err(|_| SettingsError::InvalidPayload)?;
    }
    if let Some(enabled) = patch.youtube_iframe {
        set_youtube_iframe(state, enabled, now);
    }
    if let Some(name) = patch.display_name.as_ref() {
        set_display_name(state, name.as_deref(), now).map_err(|_| SettingsError::InvalidPayload)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
